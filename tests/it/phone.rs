//! What a phone sees and does in the core protocol, against a server of the
//! test's own, with the commands on a Claude pane beside it (`prompt`,
//! `answer`), each refusing a pane not running Claude; the relay between the
//! app and the server (src/phone/relay.rs); the app's own code, run in Node;
//! and the preview.
//! The shell stands in for Claude (a session file for its pid, as Claude
//! Code writes one), and prints a prompt as Claude Code draws one; the
//! terminal's echo then shows what was pressed (`LISTEN`).

use crate::common;

#[cfg(feature = "net")]
use std::io::Write;
use std::time::{Duration, Instant};

use common::TestServer;
use common::frontend::{Phone, refused, said};
use serde_json::{Value, json};
use switchboard::mux::proto::ClientMsg;
use switchboard_protocol::RequestId;
use switchboard_protocol::action::{Answer, Outcome};
use switchboard_protocol::frontend::FrontendMessage;

/// A server with the phone app on and a terminal attached.
fn started() -> TestServer {
    let server = TestServer::start_with_settings(r#"{"phone": true}"#);
    server.attach(100, 30).wait_text("$");
    server
}

/// The first tab's first pane, its shell standing in for Claude once the
/// sidebar has read it as Claude's.
fn claude_pane(server: &TestServer) -> String {
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0].clone();
    let pid = pane["pid"].as_u64().unwrap();
    let dir = server.home.join(".claude/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let file = json!({"pid": pid, "entrypoint": "cli", "sessionId": "s-phone"});
    std::fs::write(dir.join(format!("{pid}.json")), file.to_string()).unwrap();
    wait_until(server, "the pane read as Claude's", || {
        server.list()["sessions"][0]["tabs"][0]["panes"][0]["runs_claude"] == true
    });
    pane["id"].as_str().unwrap().to_string()
}

/// The stand-in's screen and scrollback cleared, as `clear` clears them, so
/// no earlier prompt is read with a new one, and its keys listened for, by
/// the shell itself, which stays in front as Claude does: `clear` or `cat`
/// in front is a process without the session file, so the pane reads as
/// not running Claude and a sidebar scan then drops its state (working,
/// asked) for good. The terminal's echo shows what is pressed (Esc as `^[`,
/// → as `^[[C`), and each line is printed again as it comes, as `cat` did,
/// so one typed before the clear still shows after it.
const CLEAR: &str = r"printf '\033[H\033[2J\033[3J'";
const LISTEN: &str = r#"while read -r l; do printf "%s\n" "$l"; done"#;

fn wait_until(server: &TestServer, what: &str, mut done: impl FnMut() -> bool) {
    let deadline = common::deadline(Duration::from_secs(10));
    while !done() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}\nserver log: {}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn screen(server: &TestServer, pane: &str) -> String {
    server.ok(&["capture-pane", "-t", pane])
}

/// Claude Code's permission prompt, printed, then `LISTEN` echoing what is
/// pressed. Its ─ and ❯ go as octal escapes, the only ones POSIX printf
/// reads: Linux's sh is dash, whose printf has no `\x`.
fn show_prompt(server: &TestServer, pane: &str) {
    server.ok(&[
        "send-keys",
        "-t",
        pane,
        "-l",
        &format!("{CLEAR}; printf '\\342\\224\\200\\342\\224\\200\\342\\224\\200\\nDo you want to proceed?\\n\\342\\235\\257 1. Yes\\n  2. No\\n\\nEsc to cancel\\n'; {LISTEN}"),
    ]);
    server.ok(&["send-keys", "-t", pane, "Enter"]);
    wait_until(server, "the prompt shown", || {
        screen(server, pane)
            .lines()
            .any(|l| l.trim() == "Esc to cancel")
    });
}

#[test]
fn prompt_and_answer_read_and_press_a_claude_panes_prompt() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = claude_pane(&server);

    let none: Value = serde_json::from_str(&server.ok(&["prompt", "-t", &pane])).unwrap();
    assert_eq!(none, Value::Null, "no prompt at a shell's prompt");
    let (code, _, err) = server.run(&["answer", "-t", &pane, "1"]);
    assert_eq!(code, 1);
    assert!(err.contains("isn't showing a prompt"), "{err}");

    show_prompt(&server, &pane);
    let found: Value = serde_json::from_str(&server.ok(&["prompt", "-t", &pane])).unwrap();
    assert_eq!(found["question"], "Do you want to proceed?");
    assert_eq!(
        found["options"][1],
        json!({"n": 2, "label": "No", "checked": null, "detail": ""})
    );

    let (code, _, err) = server.run(&["answer", "-t", &pane, "maybe"]);
    assert_eq!(code, 1);
    assert!(err.contains("isn't one of its options"), "{err}");
    server.ok(&["set", "-t", &pane, "@agent_state", "waiting"]);
    let (code, _, err) = server.run(&["answer", "-t", &pane, "-m", "hello"]);
    assert_eq!(code, 1, "a message waits for the prompt to be answered");
    assert!(err.contains("showing a prompt"), "{err}");

    let id = found["id"].as_str().unwrap().to_string();
    let (code, _, err) = server.run(&["answer", "-t", &pane, "-h", "not-this-one", "2"]);
    assert_eq!(code, 1, "an answer meant for another prompt");
    assert!(err.contains("prompt changed"), "{err}");

    let said = server.ok(&["answer", "-t", &pane, "-h", &id, "-s", "phone", "2"]);
    assert_eq!(said.trim(), "Chose 2. No");
    wait_until(&server, "2 pressed", || {
        screen(&server, &pane).lines().any(|l| l.trim() == "2")
    });
    assert!(
        server.log().contains("from your phone: tab 1 ("),
        "logged: {}",
        server.log()
    );
}

/// A prompt of two questions as Claude Code draws one, the step at `lit`
/// on a background of its own, then `LISTEN` echoing what is pressed (← and →
/// as `^[[D` and `^[[C`). ☐ ✔ ← → ❯ ─ go as octal escapes, as above.
fn show_steps(server: &TestServer, pane: &str, lit: usize) -> Value {
    let name = |i: usize, name: &str| {
        if i == lit {
            format!(r"\033[44m {name} \033[0m")
        } else {
            format!(" {name} ")
        }
    };
    let line = format!(
        r"\342\206\220{}{}{}\342\206\222",
        name(0, r"\342\230\220 Colors"),
        name(1, r"\342\230\220 Size"),
        name(2, r"\342\234\224 Submit"),
    );
    let printed = format!(
        r"{CLEAR}; printf '{line}\n\nWhich colors?\n\n\342\235\257 1. Warm\n  2. Cool\n  3. Type something\n\342\224\200\342\224\200\342\224\200\n  4. Chat about this\n\nEnter to select\n'; {LISTEN}"
    );
    server.ok(&["send-keys", "-t", pane, "-l", &printed]);
    server.ok(&["send-keys", "-t", pane, "Enter"]);
    // Read with its step and its last choice in the one answer whose ID the
    // test goes on with, so the ID is the whole prompt's, never one drawn
    // in part.
    let read = std::cell::RefCell::new(Value::Null);
    wait_until(server, "the questions shown", || {
        let found: Value = serde_json::from_str(&server.ok(&["prompt", "-t", pane])).unwrap();
        let whole = found["options"]
            .as_array()
            .and_then(|o| o.last())
            .is_some_and(|o| o["label"] == "Chat about this");
        let shown = whole && found["shown"] == lit;
        *read.borrow_mut() = found;
        shown
    });
    read.into_inner()
}

#[test]
fn a_prompt_of_several_questions_reads_its_steps_and_steps_with_the_arrows() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = claude_pane(&server);

    let found = show_steps(&server, &pane, 0);
    let names: Vec<&str> = found["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["Colors", "Size", "Submit"]);
    assert_eq!(found["shown"], 0);
    let first = found["id"].as_str().unwrap().to_string();
    let (code, _, err) = server.run(&["answer", "-t", &pane, "-g", "back", "-h", &first]);
    assert_eq!(code, 1, "nothing before the first step");
    assert!(err.contains("first step"), "{err}");

    let said = server.ok(&[
        "answer", "-t", &pane, "-g", "forward", "-h", &first, "-s", "phone",
    ]);
    assert_eq!(said.trim(), "Stepped to Size");
    wait_until(&server, "→ pressed", || {
        screen(&server, &pane).contains("^[[C")
    });

    server.ok(&["send-keys", "-t", &pane, "C-c"]);
    let found = show_steps(&server, &pane, 1);
    let (code, _, err) = server.run(&["answer", "-t", &pane, "-g", "back", "-h", &first]);
    assert_eq!(code, 1, "the step changed since the phone read it");
    assert!(err.contains("prompt changed"), "{err}");
    let second = found["id"].as_str().unwrap().to_string();
    let said = server.ok(&["answer", "-t", &pane, "-g", "back", "-h", &second]);
    assert_eq!(said.trim(), "Stepped to Colors");
    wait_until(&server, "← pressed", || {
        screen(&server, &pane).contains("^[[D")
    });
}

#[test]
fn the_prompt_the_phone_reads_has_each_choices_explainer() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = claude_pane(&server);
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "-l",
        &format!("{CLEAR}; printf 'Which fixture?\\n\\342\\235\\257 1. Small\\n     The fixture the PR adds\\n  2. Big\\n     The stress set\\n\\nEnter to select\\n'; {LISTEN}"),
    ]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    wait_until(&server, "the question shown", || {
        screen(&server, &pane)
            .lines()
            .any(|l| l.trim() == "Enter to select")
    });
    let found: Value = serde_json::from_str(&server.ok(&["prompt", "-t", &pane])).unwrap();
    assert_eq!(found["options"][0]["detail"], "The fixture the PR adds");
    assert_eq!(found["options"][1]["detail"], "The stress set");
}

#[test]
fn an_mcp_servers_input_prompt_reads_as_accept_and_decline_and_is_answered_with_the_arrows() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = claude_pane(&server);
    // A numbered list in Claude's reply above it, which isn't the prompt.
    // ❯ ↑ ↓ go as octal escapes, as above.
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "-l",
        &format!("{CLEAR}; printf '1. Platform\\n2. Design\\n\\nMCP server \"tickets\" requests your input\\n\\nFile it in Platform?\\n\\n\\342\\235\\257 Accept   Decline\\n\\n\\342\\206\\221/\\342\\206\\223 to navigate \\302\\267 Esc to cancel\\n'; {LISTEN}"),
    ]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    wait_until(&server, "the input prompt shown", || {
        screen(&server, &pane)
            .lines()
            .any(|l| l.trim() == "↑/↓ to navigate · Esc to cancel")
    });
    let found: Value = serde_json::from_str(&server.ok(&["prompt", "-t", &pane])).unwrap();
    assert_eq!(
        found["question"],
        "MCP server \"tickets\" requests your input\nFile it in Platform?"
    );
    let labels: Vec<&str> = found["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["label"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["Accept", "Decline"]);
    assert_eq!(found["cursor"], 1);

    let id = found["id"].as_str().unwrap().to_string();
    let said = server.ok(&["answer", "-t", &pane, "-h", &id, "-s", "phone", "2"]);
    assert_eq!(said.trim(), "Chose 2. Decline");
    wait_until(&server, "↓ pressed", || {
        screen(&server, &pane).contains("^[[B")
    });
}

#[test]
fn what_the_phone_does_is_logged_and_never_a_notification() {
    let server = TestServer::start();
    let mut client = server.attach(140, 36);
    client.wait_text("$");
    let pane = claude_pane(&server);

    show_prompt(&server, &pane);
    server.ok(&["answer", "-t", &pane, "-s", "phone", "1"]);
    server.ok(&["seen", "-t", &pane, "-s", "phone"]);
    let log = server.log();
    assert!(log.contains("from your phone: tab 1 ("), "logged: {log}");
    assert!(log.contains("): Chose 1. Yes"), "logged: {log}");
    assert!(log.contains("): Marked seen"), "logged: {log}");

    // A name set after both, drawn, so the sidebar has been drawn since.
    server.ok(&["set", "-t", &pane, "@tab_name", "after the phone"]);
    let screen = client.wait_text("after the phone");
    assert!(
        !screen
            .iter()
            .any(|l| l.contains("Phone:") || l.contains("from your phone")),
        "{}",
        screen.join("\n")
    );
}

#[test]
fn a_message_reaches_a_claude_showing_no_prompt() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = claude_pane(&server);
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "-l",
        &format!("{CLEAR}; {LISTEN}"),
    ]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    std::thread::sleep(Duration::from_millis(200) * common::patience());
    server.ok(&["answer", "-t", &pane, "-m", "keep going"]);
    wait_until(&server, "the message typed", || {
        screen(&server, &pane).contains("keep going")
    });
}

#[test]
fn nothing_reaches_a_pane_not_running_claude() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    for args in [
        vec!["prompt", "-t", &pane],
        vec!["answer", "-t", &pane, "1"],
        vec!["answer", "-t", &pane, "-m", "hi"],
    ] {
        let (code, _, err) = server.run(&args);
        assert_eq!(code, 1, "{args:?}");
        assert!(err.contains("isn't running Claude"), "{args:?}: {err}");
    }
}

#[test]
fn answer_typed_in_a_pane_is_refused() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = claude_pane(&server);
    show_prompt(&server, &pane);
    let (code, _, err) = server.typed_in(&pane, &["answer", "-t", &pane, "1"]);
    assert_eq!(code, 1);
    assert!(err.contains("not typed in a pane"), "{err}");
}

/// The tab, pane or prompt `id` names in the core protocol, from the id the
/// server's commands give.
fn number(id: &str) -> u32 {
    id.trim_start_matches(['%', '@']).parse().unwrap()
}

/// The phone app's connection sends the Claude tabs alone, with the group,
/// badge and words of the sidebar's model, then what changes in them.
#[test]
fn a_phone_follows_the_claude_tabs_as_they_change() {
    let server = started();
    server.ok(&["new-tab", "-d", "-n", "plain"]);
    let pane = claude_pane(&server);

    let mut phone = Phone::connect(&server);
    let first = phone.until("the tab", |h| h["tabs"][0].is_object());
    assert_eq!(first["tabs"].as_array().unwrap().len(), 1, "{first}");
    assert_eq!(first["panes"][0]["id"], number(&pane));
    let tab = &first["tabs"][0];
    assert_eq!(tab["group"], "idle", "{first}");
    assert_eq!(tab["badge"], "idle");
    assert_eq!(first["groups"][0], json!({"key": "idle", "name": "Idle"}));
    assert!(tab["says"].is_string());

    show_prompt(&server, &pane);
    server.ok(&["set", "-t", &pane, "@agent_state", "waiting"]);
    let waiting = phone.until("the prompt", |h| {
        h["tabs"][0]["claude"] == "waiting" && h["prompts"][0].is_object()
    });
    assert_eq!(waiting["tabs"][0]["group"], "needs");
    assert_eq!(waiting["tabs"][0]["badge"], "waiting");
    assert_eq!(waiting["panes"][0]["prompt"], waiting["prompts"][0]["id"]);
    assert_eq!(waiting["prompts"][0]["options"][0]["words"], "Yes");
}

/// Claude Code's trust dialog, shown before its session file is written, as
/// a script named `claude` (read as Claude by its name) draws it, clearing
/// it at Enter: its tab waits on you with the dialog's options to tap,
/// answered as `answer -d` answers it, and a tap on it once it has gone is
/// refused. Once a session is known, a screen of the same shape (a picker in
/// a running session) is no dialog to answer from the phone.
#[test]
fn a_tab_on_the_trust_dialog_waits_on_you_and_is_answered_from_the_phone() {
    let server = started();
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let dialog = r"printf 'Do you trust the files in this folder?\n\n\342\235\257 Yes, I trust this repository\n  No, exit\n\nEnter to confirm \302\267 Esc to exit\n'";
    let script = server.home.join("bin/claude");
    std::fs::create_dir_all(script.parent().unwrap()).unwrap();
    std::fs::write(
        &script,
        format!("#!/bin/sh\n{CLEAR}\n{dialog}\nread -r l\n{CLEAR}\nwhile read -r l; do {CLEAR}; {dialog}; done\n"),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let mut phone = Phone::connect(&server);
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "-l",
        &format!("exec {}", script.display()),
    ]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);

    let waiting = phone.until("the dialog", |h| {
        h["tabs"][0]["claude"] == "waiting" && h["prompts"][0].is_object()
    });
    assert_eq!(waiting["tabs"][0]["group"], "needs", "{waiting}");
    let prompt = &waiting["prompts"][0];
    let labels: Vec<&str> = prompt["options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|o| o["words"].as_str().unwrap())
        .collect();
    assert_eq!(labels, ["Yes, I trust this repository", "No, exit"]);
    let read: Value = serde_json::from_str(&server.ok(&["prompt", "-t", &pane])).unwrap();
    let id = read["id"].as_str().unwrap().to_string();
    let shown = format!("{}:{id}", number(&pane));
    assert_eq!(prompt["id"], shown, "`prompt` reads the same dialog");
    let (code, _, err) = server.run(&["answer", "-t", &pane, "-m", "hello"]);
    assert_eq!(code, 1, "a message waits for the dialog to be answered");
    assert!(err.contains("dialog before it starts"), "{err}");

    let on = json!({"type": "prompt", "prompt": shown});
    let done = said(phone.run("answer", on.clone(), &[("choice", "1")]));
    assert_eq!(done, "Chose 1. Yes, I trust this repository");
    wait_until(&server, "the dialog gone", || {
        !screen(&server, &pane).contains("Enter to confirm")
    });
    // A tap on a dialog that has gone.
    refused(phone.run("answer", on, &[("choice", "1")]));

    // Its session known, the same screen is a picker in a running session.
    let pid = server.list()["sessions"][0]["tabs"][0]["panes"][0]["pid"]
        .as_u64()
        .unwrap();
    let dir = server.home.join(".claude/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let file = json!({"pid": pid, "entrypoint": "cli", "sessionId": "s-phone"});
    std::fs::write(dir.join(format!("{pid}.json")), file.to_string()).unwrap();
    wait_until(&server, "its session read", || {
        server.list()["sessions"][0]["tabs"][0]["panes"][0]["claude"]["session"].is_string()
    });
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    wait_until(&server, "the picker shown", || {
        screen(&server, &pane).contains("Enter to confirm")
    });
    let read: Value = serde_json::from_str(&server.ok(&["prompt", "-t", &pane])).unwrap();
    assert_eq!(read, Value::Null, "a picker in a running session");
    let (code, _, err) = server.run(&["answer", "-t", &pane, "-m", "hello"]);
    assert_eq!(code, 1);
    assert!(err.contains("answer it at the computer"), "{err}");
}

/// M-p's "Send a test notification to my phone" (`phone test`): a push to
/// each subscription of a device phone.json lists, through a stand-in push
/// service, what each answered said and kept in phone.log, and a
/// subscription the service says is gone forgotten. The push key is made
/// in the stand-in Keychain on a Mac, else in secrets.json.
#[test]
fn the_test_notification_reaches_each_phone_and_says_what_came_back() {
    use common::http::{Fake, Reply, Service};
    let server = TestServer::start();
    if switchboard::platform::NAME == "macOS" {
        common::stand_in::security(&server.home.join("bin"), &server.home.join("keychain"));
    }
    let config = server.home.join(".config/switchboard");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("phone.json"),
        json!({"owner": "me@example.com", "devices": ["phone", "tablet"]}).to_string(),
    )
    .unwrap();

    let (code, _, err) = server.run_binary(&["phone", "test"]);
    assert_eq!(code, 1);
    assert!(
        err.contains("no phone has turned on notifications"),
        "{err}"
    );

    let push = Fake::start(Service::Web, |req| match req.path() {
        "/phone" => Some(Reply::bytes(201, "text/plain", "")),
        "/tablet" => Some(Reply::bytes(410, "text/plain", "")),
        _ => None,
    });
    // RFC 8291's example browser key and secret.
    let sub = |device: &str| {
        json!({
            "device": device,
            "endpoint": format!("{}/{device}", push.url),
            "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
            "auth": "BTBZMqHH6r4Tts7J_aSIgg",
        })
    };
    let dir = server.state.join("phone");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("push.json"),
        json!([sub("phone"), sub("tablet"), sub("unlisted")]).to_string(),
    )
    .unwrap();

    let (code, out, err) = server.run_binary(&["phone", "test"]);
    assert_eq!(code, 0, "{err}");
    assert!(out.contains("phone: sent (201)"), "{out}");
    assert!(out.contains("tablet: gone (410)"), "{out}");
    let paths: Vec<String> = push.seen().iter().map(|r| r.path().to_string()).collect();
    assert_eq!(
        paths,
        ["/phone", "/tablet"],
        "a device phone.json doesn't list gets nothing"
    );
    let log = std::fs::read_to_string(dir.join("phone.log")).unwrap();
    assert!(log.contains("push to phone: sent (201)"), "{log}");
    assert!(log.contains("push to tablet: gone (410)"), "{log}");
    let kept: Value =
        serde_json::from_str(&std::fs::read_to_string(dir.join("push.json")).unwrap()).unwrap();
    let devices: Vec<&str> = kept
        .as_array()
        .unwrap()
        .iter()
        .map(|s| s["device"].as_str().unwrap())
        .collect();
    assert_eq!(devices, ["phone", "unlisted"]);
}

#[test]
fn the_tabs_the_phone_reads_carry_their_repository_branch_and_waiting_state() {
    let server = started();
    // The first tab's directory made a repository on a branch, by git's
    // own files, which the tab's name is read from.
    let git = server.home.join(".git");
    std::fs::create_dir_all(git.join("refs/heads")).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/phone-search\n").unwrap();
    std::fs::write(
        git.join("refs/heads/phone-search"),
        "0123456789abcdef0123456789abcdef01234567\n",
    )
    .unwrap();
    let pane = claude_pane(&server);

    let mut phone = Phone::connect(&server);
    let seen = phone.until("the branch", |h| h["tabs"][0]["branch"] == "phone-search");
    let tab = &seen["tabs"][0];
    assert_eq!(tab["panes"], json!([number(&pane)]));
    let home_name = server.home.canonicalize().unwrap();
    let home_name = home_name.file_name().unwrap().to_string_lossy();
    assert_eq!(tab["repository"], *home_name, "{seen}");
    assert_eq!(tab["group"], "idle", "{seen}");

    // Waiting, it still names its repository, which the drawer's filter
    // reads to keep it above the Other repos fold.
    show_prompt(&server, &pane);
    server.ok(&["set", "-t", &pane, "@agent_state", "waiting"]);
    let waiting = phone.until("it waiting", |h| h["tabs"][0]["claude"] == "waiting");
    assert_eq!(waiting["tabs"][0]["group"], "needs", "{waiting}");
    assert_eq!(waiting["tabs"][0]["repository"], *home_name, "{waiting}");
}

/// Each tab the phone reads carries its Claude's address, which names a
/// message another tab's Claude sent in a channel (board 182).
#[test]
fn the_tabs_the_phone_reads_carry_their_claudes_address() {
    let server = started();
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0].clone();
    let pid = pane["pid"].as_u64().unwrap();
    let dir = server.home.join(".claude/sessions");
    std::fs::create_dir_all(&dir).unwrap();
    let file = json!({"pid": pid, "entrypoint": "cli", "sessionId": "s-phone", "messagingSocketPath": "/tmp/cc-socks/tab-one.sock"});
    std::fs::write(dir.join(format!("{pid}.json")), file.to_string()).unwrap();

    let mut phone = Phone::connect(&server);
    let seen = phone.until("the address", |h| {
        h["panes"][0]["address"] == "uds:/tmp/cc-socks/tab-one.sock"
    });
    let id = number(pane["id"].as_str().unwrap());
    assert_eq!(seen["panes"][0]["id"], id, "{seen}");
}

/// Runs `script` in Node with assets/phone/app.js's path as its argument,
/// returning what it printed, or None without Node.
fn run_app_js(script: &str) -> Option<String> {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/phone/app.js");
    let out = match std::process::Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(&app)
        .output()
    {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            eprintln!("skipped: no node");
            return None;
        }
        result => result.unwrap(),
    };
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    Some(stdout)
}

/// A page of its own for assets/phone/app.js's channel, in Node: a stand-in
/// for the DOM's few parts the app uses, `app` its root, and `ctx`, which
/// LOADED loads the app into.
const CHANNEL_PAGE: &str = r##"
const vm = require("vm");
const fs = require("fs");
class Node {
  constructor(tag) {
    this.tagName = tag; this.children = []; this.parentNode = null; this.className = "";
    this.listeners = {}; this.options = {}; this.value = ""; this.text = "";
    this.style = Object.create({ setProperty(k, v) { this[k] = v; }, removeProperty(k) { delete this[k]; } });
    this.scrollTop = 0; this.scrollHeight = 1000; this.clientHeight = 100;
    const node = this;
    this.classList = {
      has: (c) => node.className.split(" ").includes(c),
      contains: (c) => node.classList.has(c),
      add: (c) => { if (!node.classList.has(c)) node.className = (node.className + " " + c).trim(); },
      remove: (c) => { node.className = node.className.split(" ").filter((x) => x && x !== c).join(" "); },
      toggle: (c, on) => (on ? node.classList.add(c) : node.classList.remove(c)),
    };
  }
  get textContent() { return this.text + this.children.map((c) => c.textContent).join(""); }
  set textContent(text) { this.replaceChildren(); this.text = text; }
  setAttribute(k, v) { this[k] = v; }
  addEventListener(k, f, options) { (this.listeners[k] = this.listeners[k] || []).push(f); this.options[k] = options; }
  // Sent to this node, keeping it as the target, and up through its parents.
  dispatchEvent(e) { e.target = e.target || this; for (let n = this; n; n = n.parentNode) for (const f of n.listeners[e.type] || []) f(e); }
  click() { this.dispatchEvent(new Event("click")); }
  focus() { document.activeElement = this; }
  append(...kids) { for (const k of kids) { if (k.parentNode) k.remove(); k.parentNode = this; this.children.push(k); } }
  remove() { const p = this.parentNode; if (p) { p.children = p.children.filter((c) => c !== this); this.parentNode = null; } }
  replaceChildren(...kids) { for (const c of this.children) c.parentNode = null; this.children = []; this.append(...kids); }
  replaceWith(n) { const p = this.parentNode; const i = p.children.indexOf(this); if (n.parentNode) n.remove(); p.children[i] = n; n.parentNode = p; this.parentNode = null; }
  insertBefore(n, ref) { if (n.parentNode) n.remove(); n.parentNode = this; this.children.splice(this.children.indexOf(ref), 0, n); }
  // Selectors of "tag.class" parts, separated by commas.
  matches(sel) { return sel.split(",").some((part) => { const [tag, ...classes] = part.trim().split("."); return (!tag || this.tagName === tag) && classes.every((c) => this.classList.has(c)); }); }
  closest(sel) { for (let n = this; n; n = n.parentNode) if (n.matches && n.matches(sel)) return n; return null; }
  contains(n) { for (; n; n = n.parentNode) if (n === this) return true; return false; }
  all() { return this.children.flatMap((c) => [c, ...c.all()]); }
  // Selectors of "tag.class" parts, each part a descendant of the one before;
  // an array without `find`, which a page's NodeList lacks.
  querySelectorAll(sel) {
    let found = [this];
    for (const part of sel.split(" ")) {
      const [tag, ...classes] = part.split(".");
      found = [...new Set(found.flatMap((n) => n.all()))].filter(
        (n) => (!tag || n.tagName === tag) && classes.every((c) => n.classList.has(c)),
      );
    }
    return Object.assign(found, { find: undefined });
  }
  querySelector(sel) { return this.querySelectorAll(sel)[0] || null; }
}
class Event {
  constructor(type, init) { Object.assign(this, init); this.type = type; this.defaultPrevented = false; }
  preventDefault() { this.defaultPrevented = true; }
}
const app = new Node("div");
const document = {
  activeElement: null,
  getElementById: () => app,
  addEventListener: () => {},
  createElement: (tag) => new Node(tag),
  createTextNode: (text) => Object.assign(new Node("#text"), { text }),
};
const addresses = [];
let buzzes = 0;
const ctx = vm.createContext({
  document, Node, Event, console,
  navigator: { vibrate: () => buzzes++ },
  history: { replaceState: (_, __, url) => addresses.push(url) },
  window: { addEventListener: () => {}, innerWidth: 390 },
  setTimeout,
  clearTimeout,
  location: { hash: "" },
});
"##;

/// The app loaded into CHANNEL_PAGE, with the computer it hears.
const LOADED: &str = "vm.runInContext(fs.readFileSync(process.argv[1], \"utf8\"), ctx);\n";

/// The computer as the app hears it, after a page: `tell(tabs)` and
/// `talk(pane, messages)` send what it holds, `computer.said` is what the
/// app ran or asked for and `computer.answer` what it is told.
const COMPUTER: &str = include_str!("phone_computer.js");

/// An open tab's channel (assets/phone/app.js's `channel`), run in Node over
/// a page of its own: an update from the stream, and new turns, leave the
/// composer's field in place, focused and with what was typed, and a message
/// opened with Show all open; skipped without Node.
#[test]
fn an_update_keeps_the_composer_and_the_messages_opened() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
const tab = (state, wait) => ({ pane: "%5", index: 2, name: "phone", state, wait, turn: { prompt: "go" } });
const long = { who: "claude", text: "line\n".repeat(20), at: 1 };
vm.runInContext(`
  state.me = { paired: true, computer: "mac" };
  listen();
  state.open = "5";
`, ctx);
const update = (t) => tell([t]);
update(tab("working", "Edit app.js"));
vm.runInContext("state.messages = " + JSON.stringify([long, { who: "you", text: "hi", at: 2 }]) + "; render(true);", ctx);
const field = app.querySelector(".composer textarea");
field.value = "half a thought";
field.focus();
app.querySelector("button.more").click();
update(tab("working", "Bash: cargo test"));
console.log("doing=" + app.querySelector(".doing").textContent);
console.log("same field=" + (app.querySelector(".composer textarea") === field));
console.log("typed=" + field.value);
console.log("focused=" + (document.activeElement === field && app.contains(field)));
console.log("opened=" + !app.querySelector(".body.folded"));
// New turns arriving, as takeTurns draws them.
vm.runInContext("state.messages = " + JSON.stringify([long, { who: "you", text: "hi", at: 2 }, { who: "claude", text: "done", at: 3 }]) + "; render(true);", ctx);
console.log("messages=" + app.querySelectorAll(".msg").length);
console.log("after turns=" + (app.querySelector(".composer textarea") === field) + " " + !app.querySelector(".body.folded"));
console.log("at end=" + (app.querySelector(".channel").scrollTop === 1000));
update(tab("waiting", ""));
console.log("chip=" + app.querySelector(".head .chip").textContent);
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "doing=⠹ Bash: cargo test",
            "same field=true",
            "typed=half a thought",
            "focused=true",
            "opened=true",
            "messages=3",
            "after turns=true true",
            "at end=true",
            "chip=waiting",
        ],
        "{stdout}"
    );
}

/// The channel's page with a finger: `finger.down(node)`, `finger.up(node)`
/// and `finger.scrolled()`, each heard by the document as a phone's are,
/// `update(...tabs)` the stream's message and `settled()` the wait after
/// a touch.
fn page_with_a_finger() -> String {
    let page = CHANNEL_PAGE.replacen(
        "addEventListener: () => {},",
        "heard: {}, addEventListener: (k, f) => (document.heard[k] = document.heard[k] || []).push(f),",
        1,
    );
    assert_ne!(page, CHANNEL_PAGE);
    [&page, COMPUTER, LOADED, r##"
Node.prototype.getAttribute = function (k) { return this[k] === undefined ? null : this[k]; };
Node.prototype.getBoundingClientRect = () => ({ height: 0 });
const querySelector = Node.prototype.querySelector;
Node.prototype.querySelector = function (sel) { return querySelector.call(this, sel.replace(":not(.going)", "")); };
const fire = (type, e) => (document.heard[type] || []).forEach((f) => f(e));
const finger = {
  down: (target) => fire("touchstart", { target, touches: [{ clientX: 100, clientY: 100 }] }),
  // Sent to the node touched alone, as for one no longer in the page.
  up: (node) => { for (const f of [...(node.listeners.touchend || [])]) f({ type: "touchend", target: node, touches: [] }); },
  scrolled: () => fire("scroll", {}),
};
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const settled = () => wait(400);
vm.runInContext(`state.me = { paired: true, computer: "mac" }; listen();`, ctx);
const update = (...tabs) => tell(tabs);
const tab = (n, more) => ({ pane: "%" + n, index: n, name: "tab" + n, state: "working", stage: "working", group: "Working", mark: "●", tone: "working", words: "working", ...more });
const names = () => [...app.querySelectorAll(".row")].map((r) => r.getAttribute("data-pane")).join(",");
"##].concat()
}

/// The stream's updates wait while a finger is on the drawer and while the
/// list it flicked coasts, then the newest is drawn, in the list that was
/// there; and the end of a touch is heard from a row no longer in the page.
#[test]
fn an_update_waits_for_a_finger_on_the_drawer_and_keeps_its_list() {
    let script = [
        &page_with_a_finger(),
        r##"
(async () => {
  update(tab(1), tab(2));
  const list = app.querySelector(".drawer");
  const row = app.querySelector(".row");
  finger.down(row);
  update(tab(2), tab(1));
  update(tab(3), tab(2), tab(1));
  console.log("touched=" + names() + " " + app.contains(row));
  await settled();
  console.log("held=" + names());
  finger.up(row);
  console.log("lifted=" + names());
  for (let i = 0; i < 6; i++) { await wait(50); finger.scrolled(); }
  console.log("coasting=" + names());
  await settled();
  console.log("settled=" + names() + " " + (app.querySelector(".drawer") === list));
  const gone = app.querySelector(".row");
  finger.down(gone);
  vm.runInContext("drawer()", ctx);
  finger.up(gone);
  await settled();
  update(tab(4));
  console.log("after=" + names());
  process.exit(0);
})();
"##,
    ]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            "touched=1,2 true",
            "held=1,2",
            "lifted=1,2",
            "coasting=1,2",
            "settled=3,2,1 true",
            "after=4",
        ],
        "{stdout}"
    );
}

/// A tab added above what the drawer is scrolled to moves nothing on
/// screen, and one row leaving for the top isn't followed.
#[test]
fn the_drawer_keeps_its_rows_in_place_as_tabs_change_above_them() {
    let script = [&page_with_a_finger(), r##"
// Rows 50 tall, one under the other.
Object.defineProperty(Node.prototype, "offsetHeight", { get() { return 50; } });
Object.defineProperty(Node.prototype, "offsetTop", { get() { return Math.max(0, app.querySelectorAll(".row").indexOf(this)) * 50; } });
const tabs = [1, 2, 3, 4, 5, 6, 7, 8].map((n) => tab(n));
update(...tabs);
const list = app.querySelector(".drawer");
list.scrollTop = 120;
update(tab(9), ...tabs);
console.log("added above=" + list.scrollTop);
update(tabs[4], tab(9), ...tabs.filter((t) => t.index !== 5));
console.log("one moved to the top=" + list.scrollTop);
list.scrollTop = 0;
update(tab(10), tab(9), ...tabs);
console.log("at the top=" + list.scrollTop);
// A group folded by hand keeps the scroll, its heading staying where it was tapped.
const first = tab(1, { stage: "needs", group: "Needs you" });
update(first, ...tabs.slice(1));
list.scrollTop = 20;
app.querySelector("button.label.fold").click();
console.log("folded=" + list.scrollTop + " " + app.querySelectorAll(".row").length);
process.exit(0);
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            "added above=170",
            "one moved to the top=220",
            "at the top=0",
            "folded=20 7",
        ],
        "{stdout}"
    );
}

/// New turns leave a channel scrolled up to read where it is, and follow
/// one at its end.
#[test]
fn new_turns_leave_a_channel_scrolled_up_where_it_is() {
    let script = [
        &page_with_a_finger(),
        r##"
(async () => {
  let messages = [{ who: "you", text: "go", at: 1, offset: 0 }];
  update(tab(5, { turn: { reply: "one" } }));
  vm.runInContext("openTab('5')", ctx);
  talk(5, messages);
  await wait(20);
  const list = app.querySelector(".channel");
  console.log("opened=" + list.scrollTop);
  const scrollTo = (top) => { list.scrollTop = top; list.dispatchEvent(new Event("scroll")); };
  scrollTo(300);
  messages = [...messages, { who: "claude", text: "two", at: 2, offset: 9 }];
  talk(5, messages);
  await wait(20);
  console.log("reading=" + list.scrollTop + " " + app.querySelectorAll(".msg").length);
  scrollTo(900);
  // The keyboard opens, which shortens the list with no scroll of its own.
  list.clientHeight = 40;
  list.scrollHeight = 1030;
  messages = [...messages, { who: "claude", text: "three", at: 3, offset: 19 }];
  talk(5, messages);
  await wait(20);
  console.log("at its end=" + list.scrollTop);
  // Show all on the last message grows it in place, with no scroll.
  list.scrollHeight = 1500;
  update(tab(5, { turn: { reply: "three" } }));
  console.log("opened whole=" + list.scrollTop);
  process.exit(0);
})();
"##,
    ]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            "opened=1000",
            "reading=300 2",
            "at its end=1030",
            "opened whole=1030"
        ],
        "{stdout}"
    );
}

/// A tab's first turns, read while a finger is on its prompt, wait for it;
/// and tabs a reconnect read before the stream's newest never replace them.
#[test]
fn a_read_that_answers_under_a_finger_waits_and_never_replaces_the_newest() {
    let script = [&page_with_a_finger(), r##"
(async () => {
  let closing = null;
  computer.answer = (m) => { closing = m; };
  document.removeEventListener = () => {};
  document.body = new Node("body");
  update(tab(5, { state: "waiting", prompt: { id: "p", question: "Run it?", options: [{ n: 1, label: "Yes" }] } }));
  vm.runInContext("openTab('5')", ctx);
  const button = app.querySelector(".option");
  finger.down(button);
  talk(5, [{ who: "you", text: "go", at: 1 }]);
  await wait(20);
  console.log("pressed=" + app.contains(button) + " " + app.querySelectorAll(".msg").length);
  finger.up(button);
  await settled();
  console.log("lifted=" + app.querySelectorAll(".msg").length);
  vm.runInContext("toDrawer(); reconnect()", ctx);
  const row = app.querySelector(".row");
  finger.down(row);
  update(tab(1));
  update(tab(2));
  await wait(20);
  update(tab(3));
  finger.up(row);
  await settled();
  console.log("newest=" + names());
  // A stream that drops with an update held: its tabs, not live.
  const held = app.querySelector(".row");
  finger.down(held);
  update(tab(4));
  source.readyState = 0;
  source.onerror();
  finger.up(held);
  await settled();
  console.log("dropped=" + names() + " " + vm.runInContext("state.live", ctx));
  // The stream opened again, a tab closed leaves the list once the finger has.
  await wait(1100);
  update(tab(4));
  await settled();
  const row4 = app.querySelector(".row");
  finger.down(row4);
  vm.runInContext("closeTab('4')", ctx);
  finger.down(row4);
  await wait(20);
  heard({ messages: [{ type: "outcome", request: closing.request, outcome: done("Closed") }] });
  await wait(20);
  console.log("closing=" + names());
  finger.up(row4);
  await settled();
  console.log("closed=" + names());
  // A new build's reload waits too.
  let reloads = 0;
  ctx.location.reload = () => reloads++;
  vm.runInContext("toasts = 0; sending = 0", ctx);
  finger.down(app);
  vm.runInContext("reloadWhenFree()", ctx);
  console.log("reloads=" + reloads);
  finger.up(app);
  await settled();
  console.log("then=" + reloads);
  process.exit(0);
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            "pressed=true 0",
            "lifted=1",
            "newest=3",
            "dropped=4 false",
            "closing=4",
            "closed=",
            "reloads=0",
            "then=1"
        ],
        "{stdout}"
    );
}

/// A prompt's button answers the prompt it was drawn for, so a tap on one
/// another prompt has replaced since is the computer's to refuse, never an
/// answer to the new one.
#[test]
fn a_prompts_button_answers_the_prompt_it_was_drawn_for() {
    let script = [&page_with_a_finger(), r##"
const asks = (id) => tab(5, { state: "waiting", prompt: { id, question: id + "?", options: [{ n: 1, label: "Yes" }] } });
vm.runInContext("state.open = '5'", ctx);
update(asks("old"));
const button = app.querySelector(".option");
vm.runInContext("state.tabs = " + JSON.stringify([asks("new")]), ctx);
button.click();
setImmediate(() => {
  console.log(computer.said.join(" "));
  process.exit(0);
});
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        stdout.trim(),
        r#"answer prompt old {"choice":["1"]}"#,
        "{stdout}"
    );
}

/// A prompt answered but still showing takes a tap again after a while,
/// and a stream the browser gave up on is opened again.
#[test]
fn a_prompt_still_showing_and_a_stream_given_up_on_come_back() {
    let script = [&page_with_a_finger(), r##"
(async () => {
  const timers = [];
  ctx.setTimeout = (f, ms) => timers.push([f, ms]);
  computer.answer = () => null;
  const run = (ms) => timers.filter((t) => t[1] === ms).forEach((t) => t[0]());
  const prompt = { id: "p", question: "Run it?", options: [{ n: 1, label: "Yes" }, { n: 2, label: "No" }] };
  vm.runInContext("state.open = '5'", ctx);
  update(tab(5, { state: "waiting", prompt }));
  const waits = () => app.querySelector(".option").disabled === "";
  app.querySelector(".option").click();
  update(tab(5, { state: "waiting", prompt }));
  console.log("tapped=" + waits());
  run(8000);
  console.log("later=" + waits());
  const first = source;
  first.readyState = 0;
  first.onerror();
  // Opened again by the app, saying what it holds.
  run(1000);
  console.log("dropped=" + (source === first));
  const dropped = source;
  dropped.readyState = 2;
  const answers = (status, me) => { computer.route = async () => ({ ok: status === 200, status, json: async () => me }); };
  const giveUp = async (ms) => { timers.length = 0; source.onerror(); run(ms); await wait(20); };
  answers(503, null);
  await giveUp(3000);
  console.log("off=" + (source === dropped) + " again in " + timers.map((t) => t[1]).filter((ms) => ms === 6000));
  answers(200, { paired: true });
  run(6000);
  await wait(20);
  console.log("given up=" + (source === dropped));
  update(tab(5));
  const second = source;
  second.readyState = 2;
  answers(200, { paired: false, revoked: true });
  await giveUp(3000);
  console.log("unpaired=" + (source === second) + " " + app.querySelector("h1").textContent);
  // Taken off the list: the page saying so stays, whatever was still to draw.
  vm.runInContext("state.me = { paired: true, computer: 'mac' }; listen();", ctx);
  update(tab(5));
  source.readyState = 2;
  answers(403, null);
  document.removeEventListener = () => {};
  document.body = new Node("body");
  vm.runInContext("state.open = null; render(); repoSheet()", ctx);
  await giveUp(3000);
  run(5100);
  console.log("refused=" + app.querySelector("h1").textContent + " " + vm.runInContext("state.menu", ctx));
  process.exit(0);
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            "tapped=true",
            "later=false",
            "dropped=false",
            "off=true again in 6000",
            "given up=false",
            "unpaired=true This phone was unpaired",
            "refused=Not for this device null",
        ],
        "{stdout}"
    );
}

/// A working tab's channel ends on its step and how long it has worked this
/// turn (assets/phone/app.js's `workingLine`), "working" between steps,
/// what it waits on while it waits, and never the prompt that started the
/// turn, which the drawer's words leave out too; run in Node over a page of
/// its own, skipped without Node.
#[test]
fn a_working_tabs_line_shows_its_step_and_time_never_its_prompt() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
const prompt = "Work on this GitHub issue, the phone's working line";
const tab = (extra) => ({ pane: "%5", index: 2, name: "phone", state: "working", turn: { prompt, at: Date.now() - 12 * 60000 - 5000 }, ...extra });
const update = (t) => tell([t]);
vm.runInContext(`state.me = { paired: true, computer: "mac" }; listen(); state.open = "5";`, ctx);
const line = () => app.querySelector(".doing").textContent;
update(tab({ doing: { tool: "Bash", arg: "cargo test phone", since: 1 } }));
console.log("step=" + line());
update(tab({ doing: { tool: "Read", arg: "src/remote/turns.rs", since: 1 }, turn: { prompt, at: Date.now() - 75 * 60000 } }));
console.log("later=" + line());
update(tab({ doing: null }));
console.log("between=" + line());
update(tab({ doing: null, wait: "Waiting for a build slot" }));
console.log("waits=" + line());
update(tab({ words: "Grep: doing · 12m" }));
console.log("drawer=" + vm.runInContext("sayingOf(state.tabs[0])", ctx));
console.log("prompt shown=" + app.textContent.includes(prompt));
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "step=⠹ Bash: cargo test phone · 12m",
            "later=⠹ Read: src/remote/turns.rs · 1h15m",
            "between=⠹ working · 12m",
            "waits=⠹ Waiting for a build slot",
            "drawer=Grep: doing · 12m",
            "prompt shown=false",
        ],
        "{stdout}"
    );
}

/// A working tab's composer (assets/phone/app.js's `composer`), run in
/// Node over a page of its own: empty, its button is Stop (■), which asks
/// first and stops the turn only on Stop; with words typed it is Send
/// again, which sends them as a message; on an idle tab it is Send;
/// skipped without Node.
#[test]
fn a_working_tabs_empty_composer_stops_it_after_asking() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
document.body = new Node("body");
document.removeEventListener = () => {};
const posted = computer.said;
const tab = (state, stoppable = state === "working") => ({ pane: "%5", index: 2, name: "phone", state, stoppable, wait: "", turn: { prompt: "go" } });
vm.runInContext(`
  state.me = { paired: true, computer: "mac" };
  listen();
  state.open = "5";
`, ctx);
const update = (t) => tell([t]);
const send = () => app.querySelector(".composer button.send");
const look = () => send().textContent + " " + send()["aria-label"];
const button = (label) => document.body.all().find((x) => x.tagName === "button" && x.textContent === label);
const tick = () => new Promise((r) => setImmediate(r));
const out = [];
(async () => {
  update(tab("working"));
  out.push("empty=" + look());
  send().click();
  out.push("asks=" + document.body.querySelector(".question").textContent);
  button("No").click();
  await tick();
  out.push("no=" + posted.length);
  send().click();
  button("Stop").click();
  await tick();
  out.push("stop=" + posted.join(" | "));
  const field = app.querySelector(".composer textarea");
  field.value = "after that, run the tests";
  field.dispatchEvent(new Event("input"));
  out.push("typed=" + look());
  send().click();
  await tick();
  out.push("sent=" + posted[posted.length - 1]);
  update(tab("idle"));
  out.push("idle=" + look());
  // Working where Esc wouldn't stop it (scrolled back, say): Send.
  update(tab("working", false));
  out.push("unstoppable=" + look());
  console.log(out.join("\n"));
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "empty=■ Stop",
            "asks=Stop tab 2's Claude? [Y/n]",
            "no=0",
            "stop=stop pane 5 {}",
            "typed=➤ Send",
            r#"sent=message pane 5 {"words":["after that, run the tests"]}"#,
            "idle=➤ Send",
            "unstoppable=➤ Send",
        ],
        "{stdout}"
    );
}

/// The New tab sheet (assets/phone/app.js's `newTabSheet`), run in Node
/// over a page of its own: the drawer's + opens its list on the places the
/// computer lists from the home, a channel's ⋯ on those it lists from that
/// tab's pane; the list's screen has no Start, a place tapped moves on to
/// the prompt's screen, whose place at the top goes back to the list; Start
/// asks first, only its Start opens the tab, posting the tab's pane, and
/// the app lands in its channel once the stream lists it; skipped without
/// Node.
#[test]
fn the_new_tab_sheet_lists_the_places_asks_and_lands_in_the_new_channel() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
document.body = new Node("body");
document.removeEventListener = () => {};
computer.answer = (m) => {
  if (m.type === "run") return done("Opened it in ~/code/web.", { go: { type: "tab", tab: 9 } });
  const places = m.wanted.on.type === "nothing" ? ["~/code/api", "~", "~/code/web"] : ["~/code/api", "~/code/web", "~"];
  return { type: "offers", offers: [{ action: "new-claude", choices: { place: places.map((value) => ({ value, words: value, detail: "", group: "" })) } }] };
};
const posted = () => computer.said.filter((s) => s.startsWith("new-claude"));
const read = () => { const asks = computer.said.filter((s) => s.startsWith("ask")); computer.said = posted(); return asks.join(" "); };
const tab = (pane, repo) => ({ pane: "%" + pane, index: Number(pane), name: "t" + pane, repo, state: "idle", wait: "", turn: { prompt: "go" } });
vm.runInContext(`state.me = { paired: true, computer: "mac" }; listen();`, ctx);
const update = (tabs) => tell(tabs);
const button = (label) => document.body.all().find((x) => x.tagName === "button" && x.textContent === label);
const place = (path) => document.body.all().find((x) => x.tagName === "button" && x.textContent === "\u200e" + path + "\u200e");
const listed = () => document.body.querySelectorAll(".menu-option.dir").map((n) => n.textContent.replace(/\u200e/g, "")).join(",");
const tick = () => new Promise((r) => setImmediate(r));
const out = [];
(async () => {
  update([tab("5", "web")]);
  app.querySelector(".head button.new-tab").click();
  await tick();
  out.push("drawer=" + read() + " " + listed() + " start=" + Boolean(button("Start")));
  button("Cancel").click();
  vm.runInContext('state.open = "5"; render();', ctx);
  app.querySelector(".head button.tab-menu").click();
  await tick();
  read();
  button("New tab").click();
  await tick();
  out.push("channel=" + read() + " " + listed());
  place("~/code/api").click();
  out.push("prompt=" + listed() + " start=" + Boolean(button("Start")));
  document.body.querySelector("input.field").value = "fix it";
  document.body.querySelector(".menu-option.dir.chosen").click();
  await tick();
  out.push("back=" + (read() || "no read") + " " + listed());
  place("~/code/web").click();
  out.push("kept=" + document.body.querySelector("input.field").value);
  button("Start").click();
  out.push("asks=" + document.body.querySelector(".question").textContent);
  button("No").click();
  await tick();
  out.push("no=" + posted().length);
  app.querySelector(".head button.tab-menu").click();
  button("New tab").click();
  await tick();
  place("~/code/web").click();
  document.body.querySelector("input.field").value = "fix it";
  button("Start").click();
  button("Start").click();
  await tick();
  out.push("posted=" + posted().join(" | "));
  out.push("before listed=" + vm.runInContext("state.open", ctx));
  update([tab("5", "web"), tab("9", "web")]);
  out.push("landed=" + vm.runInContext("state.open", ctx));
  console.log(out.join("\n"));
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "drawer=ask offers {\"type\":\"nothing\"} ~/code/api,~,~/code/web start=false",
            "channel=ask offers {\"type\":\"tab\",\"tab\":5} ~/code/api,~/code/web,~",
            "prompt=~/code/api start=true",
            "back=no read ~/code/api,~/code/web,~",
            "kept=fix it",
            "asks=Start Claude in ~/code/web? [Y/n]",
            "no=0",
            r#"posted=new-claude tab 5 {"place":["~/code/web"],"words":["fix it"]}"#,
            "before listed=5",
            "landed=9",
        ],
        "{stdout}"
    );
}

/// A channel scrolled to its top (assets/phone/app.js's `loadEarlier`)
/// asks for the turns before the earliest shown, says "Loading earlier…"
/// meanwhile, inserts them above with what was on screen kept in place,
/// says "Start of the conversation" once it has the first, and keeps them
/// as the newest turns are read again; skipped without Node.
#[test]
fn scrolling_to_a_channels_top_loads_the_turns_before() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
const turn = (n) => [
  { who: "you", text: "ask " + n, at: n * 10, offset: n * 10 },
  { who: "claude", text: "reply " + n, at: n * 10 + 1, offset: n * 10 + 5 },
];
const turns = (a, b) => Array.from({ length: b - a }, (_, i) => turn(a + i)).flat();
const newest = (a, b) => talk(5, turns(a, b), { from: a * 10, earlier: true });
computer.answer = (m) => (m.type === "ask" ? { type: "earlier", pane: 5, messages: turns(0, 20).map(wireSaid), from: 0, earlier: false } : done(""));
const tick = () => new Promise((r) => setTimeout(r, 0));
(async () => {
  vm.runInContext(`
    state.me = { paired: true, computer: "mac" };
    listen();
    state.open = "5";
  `, ctx);
  tell([{ pane: "%5", index: 2, name: "phone", state: "idle", turn: { prompt: "go" } }]);
  const list = app.querySelector(".channel");
  Object.defineProperty(list, "scrollHeight", { get: () => app.querySelectorAll(".msg").length * 50 });
  newest(20, 40);
  const first = () => app.querySelector(".msg .body").textContent;
  console.log("opened=" + app.querySelectorAll(".msg").length + " " + first() + " at " + list.scrollTop);
  console.log("above=" + JSON.stringify(app.querySelector(".above").textContent));
  list.scrollTop = 0;
  list.dispatchEvent(new Event("scroll"));
  console.log("above=" + app.querySelector(".above").textContent);
  for (let i = 0; i < 5; i++) await tick();
  console.log("asked=" + computer.said.join(" "));
  console.log("loaded=" + app.querySelectorAll(".msg").length + " " + first() + " at " + list.scrollTop);
  console.log("above=" + app.querySelector(".above").textContent);
  newest(21, 41);
  console.log("kept=" + app.querySelectorAll(".msg").length + " " + first());
  // More new turns than a read holds: no gap kept, the channel starts again.
  newest(70, 90);
  console.log("again=" + app.querySelectorAll(".msg").length + " " + first());
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "opened=40 ask 20 at 2000",
            "above=\"\"",
            "above=Loading earlier…",
            r#"asked=ask earlier {"pane":5,"before":200}"#,
            "loaded=80 ask 0 at 2000",
            "above=Start of the conversation",
            "kept=82 ask 0",
            "again=40 ask 70",
        ],
        "{stdout}"
    );
}

/// A conversation the computer couldn't be asked to follow is asked for
/// again; what one stream's stalled message holds up, the next stream's
/// doesn't wait for; one refused opens a stream with it, and one left while
/// the stream was down is had whole again; and the pictures turned off on the computer take the
/// turns loaded by scrolling up with them; skipped without Node.
#[test]
fn a_follow_that_fails_goes_again_and_a_stalled_message_holds_up_no_other_stream() {
    let script = [
        CHANNEL_PAGE,
        COMPUTER,
        LOADED,
        r##"
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const tabs = [{ pane: "%5", index: 2, name: "phone", state: "idle" }];
(async () => {
  vm.runInContext(`state.me = { paired: true, computer: "mac" }; listen();`, ctx);
  tell(tabs);
  computer.takes = (m) => (m.type === "follow" ? 503 : 200);
  vm.runInContext("openTab('5')", ctx);
  await wait(20);
  console.log("down=" + computer.follows.join("|"));
  computer.takes = () => 200;
  await wait(1100);
  console.log("back=" + computer.follows.join("|"));

  computer.takes = () => new Promise(() => {});
  vm.runInContext(`runAction("flag", onTab("5")).catch(() => {});`, ctx);
  await wait(5);
  computer.takes = () => 200;
  vm.runInContext("listen()", ctx);
  tell(tabs);
  vm.runInContext(`runAction("unflag", onTab("5"));`, ctx);
  await wait(5);
  console.log("ran=" + computer.ran().join("|"));

  const look = { who: "look", text: "", at: 1, offset: 10 };
  const word = (offset) => ({ who: "claude", text: "at " + offset, at: 2, offset });
  talk(5, [look, word(20), word(30)], { from: 10, shows_pictures: true });
  talk(5, [word(30), word(40)], { from: 30, shows_pictures: true });
  const held = () => vm.runInContext("state.messages.map((m) => m.who + m.offset).join()", ctx);
  console.log("kept=" + held());
  talk(5, [word(30), word(40)], { from: 30, shows_pictures: false });
  console.log("off=" + held());

  // A channel left while the stream is down isn't said to be held later.
  const conversations = (parts) => parts.filter((p) => p.type === "conversation").map((p) => p.pane).join();
  const opened = () => {
    const { parts, last } = computer.opened[computer.opened.length - 1];
    return conversations(parts) + "/" + conversations(last.parts);
  };
  vm.runInContext("line.name = null; toDrawer(); listen()", ctx);
  tell(tabs);
  vm.runInContext("line.name = null; openTab('5'); listen()", ctx);
  console.log("left=" + opened());

  // A follow refused: a stream opened with it instead.
  vm.runInContext("toDrawer()", ctx);
  tell(tabs);
  await wait(5);
  let number = null;
  computer.takes = (m) => { if (m.type === "follow") number = m.request; return 200; };
  vm.runInContext("openTab('5')", ctx);
  await wait(5);
  const streams = computer.opened.length;
  heard({ messages: [{ type: "outcome", request: number, outcome: refuse("not running Claude") }] });
  console.log("refused=" + (computer.opened.length - streams) + " " + opened());
  process.exit(0);
})();
"##,
    ]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "down=",
            "back=5",
            "ran=unflag tab 5 {}",
            "kept=look10,claude20,claude30,claude40",
            "off=claude30,claude40",
            "left=5/",
            "refused=1 5/",
        ],
        "{stdout}"
    );
}

/// A message whose answer was lost with the stream is given back, saying it
/// may have gone, and taken out again once the channel shows it did;
/// skipped without Node.
#[test]
fn a_message_whose_answer_is_lost_is_taken_back_out_once_the_channel_shows_it() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const tabs = [{ pane: "%5", index: 2, name: "phone", state: "idle" }];
const was = { who: "claude", text: "Ready.", at: 1, offset: 10 };
(async () => {
  vm.runInContext(`state.me = { paired: true, computer: "mac" }; listen();`, ctx);
  tell(tabs);
  vm.runInContext("openTab('5')", ctx);
  talk(5, [was]);
  computer.answer = () => null;
  const field = app.querySelector(".composer textarea");
  field.value = "ship it";
  field.dispatchEvent(new Event("input"));
  app.querySelector(".composer button.send").click();
  await wait(5);
  console.log("sending=" + JSON.stringify(field.value));
  source.onerror();
  await wait(5);
  console.log("lost=" + JSON.stringify(field.value) + " " + app.querySelector(".error").textContent);
  vm.runInContext("listen()", ctx);
  tell(tabs);
  talk(5, [was, { who: "you", text: "ship it", at: 2, offset: 20 }]);
  console.log("went=" + JSON.stringify(field.value) + " " + app.querySelectorAll(".error").length);
  process.exit(0);
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "sending=\"\"",
            "lost=\"ship it\" Lost the computer before it answered, so it may have been done: look before doing it again.Show the screen",
            "went=\"\" 0",
        ],
        "{stdout}"
    );
}

/// Work done on the computer is waited for past a minute while its stream
/// lives, and a look isn't; the reminder's sheet says why it has no times;
/// skipped without Node.
#[test]
fn work_on_the_computer_is_waited_for_and_a_look_that_fails_says_so() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const minutes = [];
const later = ctx.setTimeout;
ctx.setTimeout = (f, ms) => (ms === 60000 ? minutes.push(f) : later(f, ms));
const minute = () => minutes.splice(0).forEach((f) => f());
(async () => {
  vm.runInContext(`state.me = { paired: true, computer: "mac" }; listen();`, ctx);
  tell([{ pane: "%5", index: 2, name: "phone", state: "idle" }]);
  computer.answer = () => null;
  ctx.heard = [];
  vm.runInContext(`
    runAction("priority", { type: "item", view: "autopilot", item: "1" }).then((o) => heard.push(o.say), (e) => heard.push(e.message));
    askFor({ type: "offers", on: { type: "nothing" } }).then(() => heard.push("offers"), (e) => heard.push(e.message));
  `, ctx);
  await wait(5);
  minute();
  await wait(5);
  console.log("a minute=" + ctx.heard.splice(0).join("|") + " waits=" + minutes.length);
  heard({ messages: [{ type: "outcome", request: vm.runInContext("[...line.waiting.keys()][0]", ctx), outcome: done("High now.") }] });
  await wait(5);
  console.log("two=" + ctx.heard.join("|"));
  document.body = new Node("body");
  vm.runInContext("state.reminders = true; state.remindTimes = []; remindSheet('5')", ctx);
  await wait(5);
  minute();
  await wait(5);
  console.log("times=" + document.body.querySelector(".refused").textContent);
  process.exit(0);
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "a minute=Lost the computer before it answered. waits=1",
            "two=High now.",
            "times=Lost the computer before it answered.",
        ],
        "{stdout}"
    );
}

/// A menu's option still running as the app comes back on another stream is
/// waited for on the one it was asked on, and a look is asked again on the
/// new one; skipped without Node.
#[test]
fn an_option_running_as_the_app_reconnects_is_answered_on_its_stream() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const minutes = [];
const later = ctx.setTimeout;
ctx.setTimeout = (f, ms) => (ms === 60000 ? minutes.push(f) : later(f, ms));
const minute = () => minutes.splice(0).forEach((f) => f());
(async () => {
  vm.runInContext(`state.me = { paired: true, computer: "mac" }; listen();`, ctx);
  const tabs = [{ pane: "%5", index: 2, name: "phone", state: "idle" }];
  tell(tabs);
  computer.answer = () => null;
  ctx.heard = [];
  vm.runInContext(`
    runAction("priority", { type: "item", view: "autopilot", item: "1" }).then((o) => heard.push(o.say), (e) => heard.push(e.message));
    askFor({ type: "offers", on: { type: "nothing" } }).then(() => heard.push("offers"), (e) => heard.push(e.message));
  `, ctx);
  await wait(5);
  const old = source;
  const [request] = vm.runInContext("[...line.waiting.keys()]", ctx);
  computer.answer = (m) => (m.type === "ask" ? { type: "offers", offers: [] } : null);
  vm.runInContext("listen()", ctx);
  tell(tabs);
  await wait(80);
  console.log("back=" + ctx.heard.splice(0).join("|") + " asked=" + computer.said.length);
  minute();
  await wait(5);
  old.onmessage({ data: JSON.stringify({ messages: [{ type: "outcome", request, outcome: done("High now.") }] }) });
  await wait(5);
  console.log("done=" + ctx.heard.splice(0).join("|"));
  computer.answer = () => null;
  vm.runInContext(`runAction("priority", { type: "item", view: "autopilot", item: "1" }).then((o) => heard.push(o.say), (e) => heard.push("lost"));`, ctx);
  await wait(5);
  vm.runInContext("listen()", ctx);
  for (let i = 0; i < 4; i++) minute();
  await wait(5);
  const before = ctx.heard.length;
  minute();
  await wait(5);
  console.log("never=" + before + " then " + ctx.heard.join("|"));
  process.exit(0);
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        ["back=offers asked=3", "done=High now.", "never=0 then lost",],
        "{stdout}"
    );
}

/// The app started while the computer's server is down says so, and opens
/// the tab it was started for once its tabs come; skipped without Node.
#[test]
fn an_app_started_with_the_server_down_opens_its_tab_once_it_is_back() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
(async () => {
  await wait(5);
  ctx.location.hash = "#5";
  computer.route = () => Promise.resolve({ ok: true, status: 200, json: async () => ({ paired: true, computer: "mac" }) });
  vm.runInContext("start()", ctx);
  await wait(5);
  heard({ stream: "stream", screen: true });
  heard({ live: false });
  await wait(5);
  console.log("down=" + app.querySelector(".offline-line").textContent + "|" + app.querySelector(".empty").textContent);
  tell([{ pane: "%5", index: 2, name: "phone", state: "idle" }]);
  await wait(5);
  console.log("back=" + vm.runInContext("state.open + ' ' + state.live", ctx));
  process.exit(0);
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "down=Not heard from yet · trying again|Switchboard can't be reached on the computer.",
            "back=5 true",
        ],
        "{stdout}"
    );
}

/// Pasting into the composer (assets/phone/app.js's `composer`) adds the
/// clipboard's PNG, JPEG, GIF and WebP images to the ones waiting over it,
/// as + does, leaving its text to paste as the browser would, and adds none
/// while a question takes an answer of your own; skipped without Node.
#[test]
fn pasting_an_image_adds_it_over_the_composer() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
ctx.URL = { createObjectURL: (f) => "blob:" + f.name, revokeObjectURL: () => {} };
const tab = (prompt) => ({ pane: "%5", index: 2, name: "phone", state: "idle", prompt, turn: { prompt: "go" } });
vm.runInContext(`
  state.me = { paired: true, computer: "mac" };
  listen();
  state.open = "5";
`, ctx);
const update = (t) => tell([t]);
update(tab(null));
const file = (name, type) => ({ kind: "file", type, getAsFile: () => ({ name, type }) });
const paste = () => {
  const e = new Event("paste", { clipboardData: { items: [
    file("shot.png", "image/png"),
    file("doc.pdf", "application/pdf"),
    { kind: "string", type: "text/plain", getAsFile: () => null },
  ] } });
  app.querySelector(".composer textarea").dispatchEvent(e);
  return e;
};
const e = paste();
console.log("text pasted=" + !e.defaultPrevented);
console.log("shots=" + app.querySelectorAll(".tray .shot").length);
console.log("src=" + app.querySelector(".tray .shot img").src);
update(tab({ free: true, options: [] }));
paste();
console.log("answering=" + vm.runInContext("state.chosen.length", ctx));
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "text pasted=true",
            "shots=1",
            "src=blob:shot.png",
            "answering=1"
        ],
        "{stdout}"
    );
}

/// A turn's steps folded into one row (assets/phone/app.js's `turns`): a
/// turn of 12 tool calls with text between them and a final reply shows what
/// you said, `▸ 12 steps` and the reply; a tap opens the steps in order, kept
/// open across a redraw, and a second folds them; a working turn's row shows
/// its latest step; a turn with only a reply has no row. Skipped without Node.
#[test]
fn a_turns_steps_fold_into_one_row() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
const tab = (state) => ({ pane: "%5", index: 2, name: "phone", state, turn: { prompt: "go" } });
vm.runInContext(`
  state.me = { paired: true, computer: "mac" };
  listen();
  state.open = "5";
`, ctx);
const update = (t) => tell([t]);
const steps = [];
for (let i = 1; i <= 12; i++) {
  steps.push({ who: "tool", text: "Bash: step " + i, at: 10 + i });
  if (i === 6) steps.push({ who: "claude", text: "Halfway.", at: 16 });
}
const landed = [
  { who: "you", text: "Yep", at: 1 },
  ...steps,
  { who: "claude", text: "I filed the issue.", at: 30 },
  { who: "you", text: "Thanks", at: 40 },
  { who: "claude", text: "Anytime.", at: 41 },
];
const draw = (messages) => vm.runInContext("state.messages = " + JSON.stringify(messages) + "; render(true);", ctx);
const said = () => app.querySelectorAll("div.msg").map((m) => {
  const row = m.querySelector("button.steps");
  if (row) return "[" + row.textContent + " " + row["aria-expanded"] + "]";
  const tool = m.querySelector("div.tool");
  if (tool) return "tool:" + tool.textContent.replace("Bash: ", "");
  return m.querySelector("div.body").textContent.trim();
}).join(" | ");
update(tab("done"));
draw(landed);
console.log("folded=" + said());
app.querySelector("button.steps").click();
const opened = said();
console.log("opened=" + opened);
console.log("focused=" + (document.activeElement === app.querySelector("button.steps")));
update(tab("idle"));
draw([...landed]);
console.log("kept=" + (said() === opened));
app.querySelector("button.steps").click();
console.log("folded again=" + said());
update(tab("working"));
draw([{ who: "you", text: "Go", at: 50 }, { who: "tool", text: "Read app.js", at: 51 }, { who: "claude", text: "Now the tests.", at: 52 }, { who: "tool", text: "Bash: cargo test", at: 53 }]);
console.log("working=" + said());
// A turn longer than the window the computer sends, opened, stays open as
// the window slides past its first steps.
const window = (from) => Array.from({ length: 5 }, (_, i) => ({ who: "tool", text: "Bash: step " + (from + i), at: 100 + from + i }));
draw([{ who: "you", text: "Long", at: 99 }, ...window(1)]);
app.querySelector("button.steps").click();
draw(window(1));
console.log("left=" + said());
draw(window(2));
console.log("slid=" + said());
// A newer turn, once its message leaves too, takes none of that open state.
draw([...window(2), { who: "you", text: "Next", at: 200 }, { who: "tool", text: "Bash: next", at: 201 }]);
console.log("next=" + said());
// The phone's copy of a message sent from it, then the computer's.
vm.runInContext("state.messages.push({ who: \"you\", text: \"Then\", at: 300, sent: true }); render(true);", ctx);
draw([...window(3), { who: "you", text: "Next", at: 200 }, { who: "tool", text: "Bash: next", at: 201 }, { who: "you", text: "Then", at: 301 }]);
console.log("sent=" + said());
draw([{ who: "tool", text: "Bash: next", at: 201 }, { who: "tool", text: "Bash: after", at: 202 }]);
console.log("newer=" + said());
// A tab in the background (a Monitor, a /loop between runs) has ended its turn.
update(tab("background"));
draw([{ who: "you", text: "Go", at: 50 }, { who: "tool", text: "Monitor: CI", at: 51 }, { who: "claude", text: "Watching CI.", at: 52 }]);
console.log("background=" + said());
draw([{ who: "you", text: "Hi", at: 60 }, { who: "claude", text: "Hello.", at: 61 }]);
console.log("no tools=" + said());
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    let opened = [
        "opened=Yep | [▾ 12 steps true]",
        " | tool:step 1 | tool:step 2 | tool:step 3 | tool:step 4 | tool:step 5 | tool:step 6",
        " | Halfway.",
        " | tool:step 7 | tool:step 8 | tool:step 9 | tool:step 10 | tool:step 11 | tool:step 12",
        " | I filed the issue. | Thanks | Anytime.",
    ]
    .concat();
    assert_eq!(
        lines,
        [
            "folded=Yep | [▸ 12 steps false] | I filed the issue. | Thanks | Anytime.",
            opened.as_str(),
            "focused=true",
            "kept=true",
            "folded again=Yep | [▸ 12 steps false] | I filed the issue. | Thanks | Anytime.",
            "working=Go | [▸ 2 steps · Bash: cargo test false]",
            "left=[▾ 5 steps · Bash: step 5 true] | tool:step 1 | tool:step 2 | tool:step 3 | tool:step 4 | tool:step 5",
            "slid=[▾ 5 steps · Bash: step 6 true] | tool:step 2 | tool:step 3 | tool:step 4 | tool:step 5 | tool:step 6",
            "next=[▾ 5 steps true] | tool:step 2 | tool:step 3 | tool:step 4 | tool:step 5 | tool:step 6 | Next | [▸ 1 step · Bash: next false]",
            "sent=[▾ 5 steps true] | tool:step 3 | tool:step 4 | tool:step 5 | tool:step 6 | tool:step 7 | Next | [▸ 1 step false] | Then",
            "newer=[▸ 2 steps · Bash: after false]",
            "background=Go | [▸ 1 step false] | Watching CI.",
            "no tools=Hi | Hello.",
        ],
        "{stdout}"
    );
}

/// A turn that ends by running `switchboard respawn` (queue-and-clean's
/// last step, assets/phone/app.js's `turns`) keeps the text before that call
/// open after its folded steps, however many respawns follow it (a landing
/// that retried its respawn); a turn a finished background task woke
/// starts at a dim line, with no avatar. Skipped without Node.
#[test]
fn a_respawned_turns_last_line_stays_open_and_a_wake_up_is_a_dim_line() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
vm.runInContext(`
  state.me = { paired: true, computer: "mac" };
  listen();
  state.open = "5";
`, ctx);
const update = (state) => tell([{ pane: "%5", index: 2, name: "phone", state, turn: { prompt: "go" } }]);
const draw = (messages) => vm.runInContext("state.messages = " + JSON.stringify(messages) + "; render(true);", ctx);
const said = () => app.querySelectorAll("div.msg").map((m) => {
  const row = m.querySelector("button.steps");
  if (row) return "[" + row.textContent + "]";
  const tool = m.querySelector("div.tool");
  if (tool) return "tool:" + tool.textContent;
  const task = m.querySelector("div.task");
  if (task) return "dim:" + task.textContent + (m.querySelector(".avatar") ? " avatar" : "");
  return (m.querySelector(".avatar") ? "@" : "") + m.querySelector("div.body").textContent.trim();
}).join(" | ");
const landed = [
  { who: "you", text: "/queue-and-clean", at: 1 },
  { who: "tool", text: "Bash: switchboard landing", at: 2 },
  { who: "claude", text: "Landing.", at: 3 },
  { who: "tool", text: "Bash: gh pr merge", at: 4 },
  { who: "claude", text: "queue-and-clean: success (merged)", at: 5 },
  { who: "tool", text: "Bash: switchboard respawn -c '/repo' claude --resume abc", at: 6 },
];
for (const state of ["idle", "working"]) {
  update(state);
  draw(landed);
  console.log(state + "=" + said());
}
app.querySelector("button.steps").click();
console.log("opened=" + said());
app.querySelector("button.steps").click();
draw([...landed, { who: "tool", text: "Bash: switchboard respawn -c '/repo' claude --resume abc", at: 7 }]);
console.log("retried=" + said());
update("idle");
draw([
  { who: "you", text: "Watch CI", at: 10 },
  { who: "tool", text: "Monitor: CI", at: 11 },
  { who: "claude", text: "Watching.", at: 12 },
  { who: "task", text: "a background task finished", at: 20 },
  { who: "tool", text: "Bash: gh run view", at: 21 },
  { who: "claude", text: "CI passed.", at: 22 },
]);
console.log("woken=" + said());
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "idle=@/queue-and-clean | [▸ 3 steps] | @queue-and-clean: success (merged)",
            "working=@/queue-and-clean | [▸ 3 steps] | @queue-and-clean: success (merged)",
            "opened=@/queue-and-clean | [▾ 3 steps] | tool:Bash: switchboard landing | @Landing. | tool:Bash: gh pr merge | tool:Bash: switchboard respawn -c '/repo' claude --resume abc | @queue-and-clean: success (merged)",
            "retried=@/queue-and-clean | [▸ 4 steps] | @queue-and-clean: success (merged)",
            "woken=@Watch CI | [▸ 1 step] | @Watching. | dim:a background task finished | [▸ 1 step] | @CI passed.",
        ],
        "{stdout}"
    );
}

/// Swiping right in a tab's channel (assets/phone/app.js's `swipeable`), run
/// in Node over the page: a touch moving right past a third of the screen's
/// width, or flicked, opens the drawer and clears the address's tab; a short
/// one, or a quick one held still before letting go, or one a second finger
/// joins, on the channel or the drawer, slides back, leaving the tab open; one moving mostly down, or
/// starting in the composer's field or its tray of images, changes nothing,
/// while one starting on a reply's code block moves the channel; and a
/// redraw asked for mid-swipe is drawn once as it ends, leaving only the
/// screen it ended on; skipped without Node.
#[test]
fn swiping_right_in_a_channel_opens_the_drawer() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
const tab = (wait) => ({ pane: "%5", index: 2, name: "phone", state: "working", wait, turn: { prompt: "go" } });
const update = (t) => tell([t]);
let drawn = 0;
const channel = ctx.channel;
ctx.channel = (stick) => { drawn++; channel(stick); };
const open = () => vm.runInContext(`state.open = "5"; render();`, ctx);
vm.runInContext(`state.me = { paired: true, computer: "mac" }; listen();`, ctx);
update(tab("Edit app.js"));
open();
const screens = () => app.children.map((c) => (c.className.includes("drawer-screen") ? "drawer" : "channel")).join(",");
const touch = (type, x, y, at, on) => {
  const e = new Event(type, { touches: type === "touchend" ? [] : [{ clientX: x, clientY: y }], timeStamp: at });
  (on || app.children[app.children.length - 1]).dispatchEvent(e);
  return e.defaultPrevented;
};
// A path of touches from (x, y), each move `step` milliseconds apart, then let go.
const swipe = (points, step, on) => {
  touch("touchstart", points[0][0], points[0][1], 0, on);
  const prevented = points.slice(1).map(([x, y], i) => touch("touchmove", x, y, (i + 1) * step, on));
  return prevented;
};
const slid = () => new Promise((done) => setTimeout(done, 300));
(async () => {
  const screen = app.children[0];
  console.log("move not passive=" + (screen.options.touchmove.passive === false));
  console.log("down=" + swipe([[100, 300], [104, 320], [110, 380]], 100) + " " + screens());
  touch("touchend", 0, 0, 400);
  const field = app.querySelector(".composer textarea");
  console.log("field=" + swipe([[20, 600], [80, 600], [300, 600]], 100, field) + " " + screens());
  touch("touchend", 0, 0, 400, field);
  vm.runInContext(`state.chosen = [{ file: "a.png", url: "blob:a" }]; render();`, ctx);
  const shot = app.querySelector(".tray img");
  console.log("tray=" + swipe([[20, 500], [80, 500], [300, 500]], 100, shot) + " " + screens());
  touch("touchend", 0, 0, 400, shot);
  vm.runInContext(`state.chosen = []; render();`, ctx);
  // A reply's code block, which wraps rather than scrolling, so a swipe
  // starting on it moves the channel, sliding back once let go short.
  const pre = new Node("pre");
  app.querySelector(".messages").append(pre);
  console.log("code=" + swipe([[20, 200], [40, 204], [100, 206]], 200, pre) + " " + screens());
  touch("touchend", 0, 0, 800, pre);
  await slid();
  console.log("code back=" + vm.runInContext("state.open", ctx) + " " + screens());
  pre.remove();
  // A short swipe, with the stream and another caller asking for redraws.
  drawn = 0;
  console.log("short=" + swipe([[20, 300], [40, 304], [100, 306]], 200) + " " + screens() + " " + app.children[1].style.transform);
  update(tab("Bash: cargo test"));
  vm.runInContext("render(true)", ctx);
  console.log("held=" + drawn + " " + app.querySelector(".doing").textContent);
  touch("touchend", 0, 0, 400);
  await slid();
  console.log("back=" + vm.runInContext("state.open", ctx) + " " + screens() + " drawn " + drawn + " " + app.querySelector(".doing").textContent + " " + JSON.stringify(app.children[0].style.transform));
  // Quick, then held still before letting go.
  swipe([[20, 300], [40, 300], [90, 300]], 10);
  touch("touchend", 0, 0, 600);
  await slid();
  console.log("paused=" + vm.runInContext("state.open", ctx) + " " + screens());
  // A second finger mid-swipe.
  swipe([[20, 300], [40, 300], [90, 300]], 100);
  touch("touchstart", 90, 300, 300);
  await slid();
  console.log("second finger=" + vm.runInContext("state.open", ctx) + " " + screens() + " " + JSON.stringify(app.children[0].style.transform));
  // A second finger on the drawer it uncovered, then the first let go far.
  swipe([[20, 300], [40, 300], [90, 300]], 100);
  touch("touchstart", 30, 300, 300, app.children[0].children[0]);
  touch("touchmove", 300, 300, 400);
  touch("touchend", 0, 0, 500);
  await slid();
  console.log("on the drawer=" + vm.runInContext("state.open", ctx) + " " + screens() + " buzzes=" + buzzes);
  // Past a third of the width.
  addresses.length = 0;
  // Past it, back short of it and past it again: one buzz, as it first crosses.
  swipe([[20, 300], [60, 300], [200, 310], [100, 310], [200, 310]], 100);
  touch("touchend", 0, 0, 600);
  await slid();
  console.log("far=" + vm.runInContext("state.open", ctx) + " " + screens() + " " + addresses.join("") + " buzzes=" + buzzes);
  // A flick: short, but quick.
  open();
  swipe([[20, 300], [40, 300], [90, 300]], 10);
  touch("touchend", 0, 0, 30);
  await slid();
  console.log("flick=" + vm.runInContext("state.open", ctx) + " " + screens());
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "move not passive=true",
            "down=false,false channel",
            "field=false,false channel",
            "tray=false,false channel",
            "code=true,true drawer,channel",
            "code back=5 channel",
            "short=true,true drawer,channel translateX(80px)",
            "held=0 ⠹ Edit app.js",
            r#"back=5 channel drawn 1 ⠹ Bash: cargo test """#,
            "paused=5 channel",
            r#"second finger=5 channel """#,
            "on the drawer=5 channel buzzes=0",
            "far=null drawer # buzzes=1",
            "flick=null drawer",
        ],
        "{stdout}"
    );
}

/// An image shown whole (assets/phone/app.js's `full`), run in Node over a
/// page of its own: a pinch zooms it about the fingers up to 5×, a drag pans
/// it with its edges held at the screen's, a double tap toggles 2.5× and
/// fitted, a tap closes it only while fitted, an update keeps its zoom, and
/// its × closes it; skipped without Node.
#[test]
fn an_image_shown_whole_pinches_pans_and_double_taps() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
computer.answer = () => refuse("It is no longer kept.");
ctx.window.innerHeight = 800;
const tab = { pane: "%5", index: 2, name: "phone", state: "working", wait: "", turn: { prompt: "go" } };
const update = () => tell([tab]);
vm.runInContext(`state.me = { paired: true, computer: "mac" }; listen();`, ctx);
update();
let at = 0;
const show = () => {
  vm.runInContext(`state.open = "5"; state.full = "a.png"; render();`, ctx);
  // Fitted: the whole width, centered under the notch's padding.
  app.querySelector(".full img").getBoundingClientRect = () => ({ left: 0, top: 200, width: 390, height: 400 });
};
const img = () => app.querySelector(".full img");
const shown = () => (img() ? JSON.stringify(img().style.transform || "fitted") : "closed");
const send = (type, init) => { at += 20; img().dispatchEvent(new Event(type, { timeStamp: at, ...init })); };
const ptr = (type, id, x, y) => send(type, { pointerId: id, clientX: x, clientY: y });
const tap = (x, y) => { ptr("pointerdown", 9, x, y); ptr("pointerup", 9, x, y); send("click", { clientX: x, clientY: y }); };
const wait = (ms) => new Promise((done) => setTimeout(done, ms));
(async () => {
  show();
  // Two fingers 100px apart, spread to 300px, their middle moved 100px right.
  ptr("pointerdown", 1, 100, 300);
  ptr("pointerdown", 2, 200, 300);
  ptr("pointermove", 2, 400, 300);
  console.log("pinched=" + shown());
  ptr("pointermove", 2, 2000, 300);
  console.log("most=" + shown().includes("scale(5)"));
  ptr("pointermove", 2, 150, 300);
  console.log("least=" + shown());
  ptr("pointermove", 2, 400, 300);
  ptr("pointerup", 2, 400, 300);
  ptr("pointerup", 1, 100, 300);
  send("click", { clientX: 250, clientY: 300 });
  tap(250, 300);
  await wait(400);
  console.log("tapped zoomed=" + shown());
  // Dragged far left, held at the right edge.
  ptr("pointerdown", 1, 100, 100);
  ptr("pointermove", 1, -900, 100);
  ptr("pointerup", 1, -900, 100);
  console.log("panned=" + shown());
  update();
  console.log("updated=" + shown());
  tap(100, 300);
  tap(100, 300);
  console.log("double=" + shown());
  tap(100, 300);
  tap(100, 300);
  console.log("again=" + shown() + " settle=" + img().classList.has("settle"));
  app.querySelector(".full button.close").click();
  console.log("x=" + shown());
  show();
  console.log("reopened=" + shown());
  tap(100, 300);
  console.log("before=" + shown());
  await wait(400);
  console.log("tapped fitted=" + shown());
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            r#"pinched="translate(-200px, -200px) scale(3)""#,
            "most=true",
            r#"least="fitted""#,
            r#"tapped zoomed="translate(-200px, -200px) scale(3)""#,
            r#"panned="translate(-780px, -200px) scale(3)""#,
            r#"updated="translate(-780px, -200px) scale(3)""#,
            r#"double="fitted""#,
            r#"again="translate(-150px, -200px) scale(2.5)" settle=true"#,
            "x=closed",
            r#"reopened="fitted""#,
            r#"before="fitted""#,
            "tapped fitted=closed",
        ],
        "{stdout}"
    );
}

/// The drawer ends on the app's build, short, says it is updating while the
/// page or its worker isn't the server's build, and which is behind once
/// the update failed; every request names both.
#[test]
fn the_drawer_ends_on_the_build_and_says_when_the_worker_is_behind() {
    let script = r#"
const vm = require("vm");
const fs = require("fs");
const source = fs.readFileSync(process.argv[1], "utf8").replace('const BUILD = "dev";', 'const BUILD = "1a2b3c4d5e6f";');
const ctx = vm.createContext({
  Node: class Node {},
  document: { getElementById: () => ({ querySelector: () => null }), addEventListener: () => {}, createElement: (tag) => ({ tag, children: [], className: "", setAttribute() {}, append(...k) { this.children.push(...k); } }), createTextNode: (text) => ({ text }) },
  window: { addEventListener: () => {} },
  history: { replaceState: (_, __, url) => console.log("address=" + url) },
  location: { reload: () => console.log("reloaded") },
  fetch: () => new Promise(() => {}),
  setTimeout,
  clearTimeout,
  console,
});
vm.runInContext(source, ctx);
const line = ([worker, server, failed]) => vm.runInContext(`
  workerBuild = ${JSON.stringify(worker)};
  state.me = { build: ${JSON.stringify(server)} };
  failedFor = ${JSON.stringify(failed || null)};
  ((l) => l.className + "=" + l.children.map((c) => c.text).join("") + "|" + buildHeader()["X-Switchboard-Build"])(buildLine());
`, ctx);
// [the worker's build, the server's, the build an update to failed]; a
// server older than the page names none.
for (const c of [
  [null, "1a2b3c4d5e6f"],
  ["none", "1a2b3c4d5e6f"],
  ["1a2b3c4d5e6f", "1a2b3c4d5e6f"],
  ["9f8e7d6c5b4a", "1a2b3c4d5e6f"],
  ["unknown", "1a2b3c4d5e6f"],
  ["9f8e7d6c5b4a", "9f8e7d6c5b4a"],
  ["1a2b3c4d5e6f", "9f8e7d6c5b4a"],
  ["9f8e7d6c5b4a", undefined],
  ["9f8e7d6c5b4a", "1a2b3c4d5e6f", "1a2b3c4d5e6f"],
  ["unknown", "1a2b3c4d5e6f", "1a2b3c4d5e6f"],
  ["9f8e7d6c5b4a", "9f8e7d6c5b4a", "9f8e7d6c5b4a"],
  ["1a2b3c4d5e6f", "9f8e7d6c5b4a", "9f8e7d6c5b4a"],
]) console.log(line(c));
// A page left open across a restart reads the server's build again and,
// with no worker controlling it, reloads on the drawer.
vm.runInContext(`workerBuild = "none"; failedFor = null; state.me = { build: "1a2b3c4d5e6f" };`, ctx);
ctx.fetch = async () => ({ status: 200, ok: true, json: async () => ({ paired: true, build: "9f8e7d6c5b4a" }) });
vm.runInContext("readServerBuild()", ctx).then(() => console.log("server=" + vm.runInContext("state.me.build", ctx)));
"#;
    let Some(out) = run_app_js(script) else {
        return;
    };
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "build-line=build 1a2b3c4|page=1a2b3c4d5e6f",
            "build-line=build 1a2b3c4|page=1a2b3c4d5e6f worker=none",
            "build-line=build 1a2b3c4|page=1a2b3c4d5e6f worker=1a2b3c4d5e6f",
            "build-line=Updating to 1a2b3c4…|page=1a2b3c4d5e6f worker=9f8e7d6c5b4a",
            "build-line=Updating to 1a2b3c4…|page=1a2b3c4d5e6f worker=unknown",
            "build-line=Updating to 9f8e7d6…|page=1a2b3c4d5e6f worker=9f8e7d6c5b4a",
            "build-line=Updating to 9f8e7d6…|page=1a2b3c4d5e6f worker=1a2b3c4d5e6f",
            "build-line=Updating to 1a2b3c4…|page=1a2b3c4d5e6f worker=9f8e7d6c5b4a",
            "build-line behind=worker behind, close and reopen the app|page=1a2b3c4d5e6f worker=9f8e7d6c5b4a",
            "build-line behind=worker behind, close and reopen the app|page=1a2b3c4d5e6f worker=unknown",
            "build-line behind=app behind, close and reopen the app|page=1a2b3c4d5e6f worker=9f8e7d6c5b4a",
            "build-line behind=worker behind, close and reopen the app|page=1a2b3c4d5e6f worker=1a2b3c4d5e6f",
            "address=#",
            "reloaded",
            "server=9f8e7d6c5b4a",
        ],
        "{out}"
    );
}

/// A channel's page (CHANNEL_PAGE) with a service worker controlling it
/// whose registration counts `update()`s, `controllerchange` in
/// `swListeners`, and each reload recorded with the address it reloaded.
/// Its MessageChannel hands the worker a port that answers at once.
fn page_with_a_worker() -> String {
    let stand_in = r##"
const swListeners = {};
const registration = { updates: 0, installing: null, waiting: null, active: null, async update() { this.updates++; this.installing = {}; } };
// The worker answers its build, "dev" as the page's, on the port it is sent.
const serviceWorker = { controller: { postMessage: (message, ports) => ports && ports[0].reply({ build: "dev" }) }, addEventListener: (k, f) => { swListeners[k] = f; }, getRegistration: async () => registration };
const reloads = [];
"##;
    let page = CHANNEL_PAGE
        .replace(
            "  setTimeout,\n",
            "  MessageChannel: class { constructor() { const port1 = { close() {} }; this.port1 = port1; this.port2 = { reply: (data) => port1.onmessage({ data }) }; } },\n  setTimeout,\n",
        )
        .replace(
            "navigator: { vibrate: () => buzzes++ },",
            "navigator: { vibrate: () => buzzes++, serviceWorker },",
        )
        .replace(
            "location: { hash: \"\" },",
            "location: { hash: \"\", reload: () => reloads.push(addresses[addresses.length - 1]) },",
        );
    assert!(
        page.contains("serviceWorker }")
            && page.contains("reloads.push")
            && page.contains("MessageChannel")
    );
    [
        stand_in,
        &page,
        COMPUTER,
        LOADED,
        r##"
const tab = { pane: "%5", index: 2, name: "phone", state: "idle", turn: { prompt: "go" } };
const update = (build) => tell([tab], { build });
const tick = () => new Promise((r) => setTimeout(r, 0));
vm.runInContext(`
  state.me = { paired: true, computer: "mac", build: "dev" };
  workerBuild = "dev";
  listen();
  state.open = "5";
`, ctx);
"##,
    ]
    .concat()
}

/// A new build on the stream (assets/phone/app.js's `catchUp`) asks the
/// browser for the new worker, says it is updating, and, as the new worker
/// takes over, reloads the page on the tab it had open; skipped without
/// Node.
#[test]
fn a_new_build_on_the_stream_updates_the_worker_and_reloads_on_the_open_tab() {
    let script = [&page_with_a_worker(), r##"
(async () => {
  update("dev");
  await tick();
  console.log("same build=" + registration.updates);
  update("new");
  await tick();
  console.log("new build=" + registration.updates + " " + vm.runInContext("buildLine().textContent", ctx));
  update("new");
  await tick();
  console.log("again=" + registration.updates + " reloads=" + reloads.length);
  swListeners.controllerchange();
  console.log("reloaded=" + reloads.join(" "));
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [
            "same build=0",
            "new build=1 Updating to new…",
            "again=1 reloads=0",
            "reloaded=#5",
        ],
        "{stdout}"
    );
}

/// A new worker taking over while the composer holds a draft waits to
/// reload until the draft is cleared; skipped without Node.
#[test]
fn an_update_waits_for_a_draft_in_the_composer_to_be_cleared() {
    let script = [
        &page_with_a_worker(),
        r##"
(async () => {
  update("dev");
  const field = app.querySelector(".composer textarea");
  field.value = "half a thought";
  field.dispatchEvent(new Event("input"));
  update("new");
  await tick();
  swListeners.controllerchange();
  console.log("drafting=" + reloads.length);
  update("new");
  console.log("redrawn=" + reloads.length);
  field.value = "";
  field.dispatchEvent(new Event("input"));
  console.log("cleared=" + reloads.join(" "));
})();
"##,
    ]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        ["drafting=0", "redrawn=0", "cleared=#5"],
        "{stdout}"
    );
}

/// A draft sent while an update waits on it holds the reload until the
/// message has gone, so the reload never cuts it off; skipped without Node.
#[test]
fn an_update_waits_for_a_message_being_sent() {
    let script = [
        &page_with_a_worker(),
        r##"
(async () => {
  update("dev");
  const field = app.querySelector(".composer textarea");
  field.value = "half a thought";
  field.dispatchEvent(new Event("input"));
  update("new");
  await tick();
  swListeners.controllerchange();
  let sending = null;
  computer.answer = (m) => { sending = m; };
  app.querySelector(".composer button.send").click();
  await tick();
  update("new");
  console.log("sending=" + reloads.length + " " + JSON.stringify(field.value));
  heard({ messages: [{ type: "outcome", request: sending.request, outcome: done("") }] });
  for (let i = 0; i < 5; i++) await tick();
  console.log("just sent=" + reloads.length);
  await new Promise((r) => setTimeout(r, 3100));
  console.log("sent=" + reloads.join(" "));
})();
"##,
    ]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        stdout.lines().collect::<Vec<_>>(),
        [r#"sending=0 """#, "just sent=0", "sent=#5"],
        "{stdout}"
    );
}

/// The drawer's search (assets/phone/app.js's `groups`), run in Node over
/// tabs as the phone reads them; skipped without Node.
#[test]
fn the_drawers_search_keeps_the_tabs_matching_in_their_groups() {
    // The page's own globals stood in for, its start left waiting on a
    // fetch that never answers, so only its functions run.
    let script = r#"
const vm = require("vm");
const fs = require("fs");
const ctx = vm.createContext({
  document: { getElementById: () => null, addEventListener: () => {} },
  window: { addEventListener: () => {} },
  fetch: () => new Promise(() => {}),
  console,
});
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
const run = (q) => vm.runInContext(`
  state.tabs = [
    { index: 2, name: "stable note IDs", repo: "switchboard", branch: "stable-note-ids", state: "waiting", needs: true, wait: "Bash: git push", stage: "needs", group: "Needs you", words: "waiting on you · Bash: git push" },
    { index: 3, name: "M-d uncommitted", repo: "switchboard", branch: "diff-uncommitted", state: "working", wait: "Edit diff.rs", stage: "working", group: "Working", words: "working · Edit diff.rs" },
    { index: 8, name: "handoff", repo: "notes-sync", branch: "main", state: "idle", stage: "idle", group: "Idle", words: "idle for 2h" },
  ];
  JSON.stringify(groups(wordsOf(${JSON.stringify(q)})).map((g) => [g.name, g.tabs.map((t) => t.index)]));
`, ctx);
for (const q of ["", "HANDOFF", "3", "diff-UNCOMMITTED", "note sync", "deploy"]) console.log(q + "=" + run(q));
"#;
    let Some(stdout) = run_app_js(script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            r#"=[["Needs you",[2]],["Working",[3]],["Idle",[8]]]"#,
            // By name, case aside: the other groups, left with none, dropped.
            r#"HANDOFF=[["Idle",[8]]]"#,
            // By number.
            r#"3=[["Working",[3]]]"#,
            // By branch.
            r#"diff-UNCOMMITTED=[["Working",[3]]]"#,
            // Every word typed: "note" alone would keep tab 2 too.
            r#"note sync=[["Idle",[8]]]"#,
            "deploy=[]",
        ],
        "{stdout}"
    );
}

/// The drawer's groups (assets/phone/app.js's `groups` and `foldGroup`), run in
/// Node over a page made of plain objects: each tab under the group the
/// server sent with it, in the sidebar's order, a tab waiting on a shell
/// under Monitoring and a queued one under In merge queue with its place; a
/// heading folding and unfolding its group, the fold kept across a reload,
/// and a search opening a folded group while it has words; skipped without
/// Node.
#[test]
fn the_drawers_groups_fold_and_a_search_opens_them() {
    let script = [PRELUDE, COMPUTER].concat()
        + r#"
const store = { data: {}, getItem(k) { return k in this.data ? this.data[k] : null; }, setItem(k, v) { this.data[k] = String(v); } };
ctx.localStorage = store;
const base = Object.assign({}, ctx);
const TABS = [
  { index: 1, pane: "%1", name: "asks", state: "waiting", needs: true, stage: "needs", group: "Needs you", group_tone: "needs", mark: "●", tone: "needs", words: "waiting on you" },
  { index: 2, pane: "%2", name: "paging", state: "working", stage: "working", group: "Working", group_tone: "working", mark: "⠋", spins: true, tone: "working", words: "working 2m" },
  { index: 3, pane: "%3", name: "load test", state: "background", stage: "monitoring", group: "Monitoring", group_tone: "working", mark: "⠋", spins: true, tone: "working", words: "waiting on 1 shell", turn: { prompt: "(a background task finished)" } },
  { index: 4, pane: "%4", name: "webhooks", state: "idle", stage: "queued", group: "In merge queue", group_tone: "landing", mark: "▲", tone: "landing", words: "in merge queue at 2" },
  { index: 5, pane: "%5", name: "handoff", state: "idle", stage: "idle", group: "Idle", group_tone: "idle", mark: "○", tone: "idle", words: "idle for 2h" },
];
const load = (c) => {
  app.replaceChildren();
  vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), c);
  vm.runInContext("state.me = { paired: true, computer: 'studio' }; state.live = true; state.tabs = " + JSON.stringify(TABS) + "; render();", c);
};
load(ctx);
const heads = () => app.all((x) => x.attrs["data-stage"]).map((x) => x.text + (x.attrs["aria-expanded"] === "false" ? "*" : "") + (x.tag === "button" ? "" : "!")).join(",");
const head = (stage) => app.all((x) => x.attrs["data-stage"] === stage)[0];
const rows = () => app.all((x) => x.attrs["data-pane"]).map((x) => x.text).join(" | ");
const out = [];
out.push("heads=" + heads());
out.push("rows=" + rows());
head("working").fire("click");
out.push("folded=" + heads() + " rows=" + app.all((x) => x.attrs["data-pane"]).map((x) => x.attrs["data-pane"]).join());
head("working").fire("click");
out.push("open=" + heads());
head("idle").fire("click");
out.push("kept=" + store.data["drawer-folds"]);
// Reloaded: the page's script run again over the same storage.
const again = vm.createContext(Object.assign({}, base));
load(again);
out.push("reloaded=" + heads());
vm.runInContext("state.search = 'handoff'; drawer();", again);
out.push("search=" + heads() + " rows=" + rows());
// A tap on a heading during a search changes no fold.
head("idle").fire("click");
vm.runInContext("state.search = ''; drawer();", again);
out.push("cleared=" + heads());
// A tab starting to wait shows under Needs you, open.
vm.runInContext("state.tabs.unshift({ index: 6, pane: '%6', name: 'new', state: 'waiting', needs: true, stage: 'needs', group: 'Needs you', mark: '●', tone: 'needs', words: 'waiting on you' }); drawer();", again);
out.push("waits=" + heads() + " rows=" + app.all((x) => x.attrs["data-pane"]).map((x) => x.attrs["data-pane"]).join());
console.log(out.join("\n"));
"#;
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "heads=▾ Needs you1,▾ Working1,▾ Monitoring1,▾ In merge queue1,▾ Idle1",
            "rows=●1askswaiting on you | ⠹2pagingworking 2m | ⠹3load testwaiting on 1 shell | ▲4webhooksin merge queue at 2 | ○5handoffidle for 2h",
            "folded=▾ Needs you1,▸ Working1*,▾ Monitoring1,▾ In merge queue1,▾ Idle1 rows=1,3,4,5",
            "open=▾ Needs you1,▾ Working1,▾ Monitoring1,▾ In merge queue1,▾ Idle1",
            r#"kept=["idle"]"#,
            "reloaded=▾ Needs you1,▾ Working1,▾ Monitoring1,▾ In merge queue1,▸ Idle1*",
            "search=▾ Idle1! rows=○5handoffidle for 2h",
            "cleared=▾ Needs you1,▾ Working1,▾ Monitoring1,▾ In merge queue1,▸ Idle1*",
            "waits=▾ Needs you2,▾ Working1,▾ Monitoring1,▾ In merge queue1,▸ Idle1* rows=6,1,2,3,4",
        ],
        "{stdout}"
    );
}

/// Claude's replies (assets/phone/app.js's `markdown`), rendered in Node
/// with the vendored markdown-it over a stand-in document and read back as
/// HTML: a table in a box of its own with its header row, a link by its
/// text opening in the browser, a code block, raw HTML and a `javascript:`
/// link left as text, and a message of yours left as typed; skipped without
/// Node.
#[test]
fn claudes_replies_are_markdown_and_yours_stay_text() {
    let script = r##"
const vm = require("vm");
const fs = require("fs");
const path = require("path");
class Node {
  constructor(tag) { this.tagName = tag; this.children = []; this.attrs = {}; this.className = ""; this.text = ""; this.listeners = {};
    const node = this;
    this.classList = { add: (c) => { node.className = (node.className + " " + c).trim(); }, remove() {} };
  }
  get textContent() { return this.text + this.children.map((c) => c.textContent).join(""); }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  addEventListener(k, f) { this.listeners[k] = f; }
  append(...kids) { this.children.push(...kids); }
  all() { return this.children.flatMap((c) => [c, ...c.all()]); }
}
// An element as HTML, its text escaped, to read what was built.
const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const html = (n) => n.tagName === "#text" ? esc(n.text)
  : "<" + n.tagName + (n.className ? ' class="' + n.className + '"' : "")
    + Object.entries(n.attrs).map(([k, v]) => " " + k + '="' + v + '"').join("") + ">"
    + n.children.map(html).join("") + "</" + n.tagName + ">";
const ctx = vm.createContext({
  Node,
  document: { getElementById: () => null, addEventListener: () => {}, createElement: (t) => new Node(t), createTextNode: (text) => Object.assign(new Node("#text"), { text }) },
  window: { addEventListener: () => {} },
  fetch: () => new Promise(() => {}),
  console,
});
vm.runInContext(fs.readFileSync(path.join(path.dirname(process.argv[1]), "markdown-it.min.js"), "utf8"), ctx);
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
const body = (who, text) => {
  ctx.m = { who, text, at: 1 };
  const msg = vm.runInContext("message(m, 0, [m])", ctx);
  return msg.children.find((c) => c.className.split(" ").includes("body"));
};
const cases = [
  ["claude", "| Tab | State |\n| --- | :-: |\n| 12 | **waiting** |"],
  ["claude", "See [#12](https://github.com/o/r/issues/12)."],
  ["claude", "```rust\nfn main() {}\n```"],
  ["claude", "<img src=x onerror=alert(1)>"],
  ["claude", "[run](javascript:alert(1)) and [mail](mailto:a@b.c)"],
  ["claude", "Updated README.md; see https://example.com"],
  ["you", "make it **bold** <b>"],
];
for (const [who, text] of cases) console.log(html(body(who, text)));
// Folded by the text shown: a long address alone doesn't fold a reply.
console.log("long link folded=" + body("claude", "[x](https://example.com/" + "a".repeat(800) + ")").className.includes("folded"));
console.log("long text folded=" + body("claude", "word ".repeat(150)).className.includes("folded"));
// Folded by the lines shown: a table's separator and the blank lines
// between blocks aren't lines, a code block's lines are.
console.log("short table folded=" + body("claude", "| a |\n| - |\n" + "| x |\n".repeat(9)).className.includes("folded"));
console.log("loose list folded=" + body("claude", "- x\n\n".repeat(6)).className.includes("folded"));
console.log("long code folded=" + body("claude", "```\n" + "x\n".repeat(12) + "```").className.includes("folded"));
"##;
    let Some(stdout) = run_app_js(script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            r#"<div class="body md"><div class="table"><table><thead><tr><th>Tab</th><th class="center">State</th></tr></thead><tbody><tr><td>12</td><td class="center"><strong>waiting</strong></td></tr></tbody></table></div></div>"#,
            r#"<div class="body md"><p>See <a href="https://github.com/o/r/issues/12" target="_blank" rel="noopener noreferrer">#12</a>.</p></div>"#,
            r#"<div class="body md"><pre><code>fn main() {}</code></pre></div>"#,
            r#"<div class="body md"><p>&lt;img src=x onerror=alert(1)&gt;</p></div>"#,
            r#"<div class="body md"><p>[run](javascript:alert(1)) and <span class="link">mail</span></p></div>"#,
            r#"<div class="body md"><p>Updated README.md; see <a href="https://example.com" target="_blank" rel="noopener noreferrer">https://example.com</a></p></div>"#,
            r#"<div class="body">make it **bold** &lt;b&gt;</div>"#,
            "long link folded=false",
            "long text folded=true",
            "short table folded=false",
            "loose list folded=false",
            "long code folded=true",
        ],
        "{stdout}"
    );
}

/// A `mermaid` block in Markdown (assets/phone/app.js's `diagram`), in Node
/// with a stand-in for Mermaid: no script loaded for a page without one;
/// Mermaid
/// loaded once, set to its strict security level with no HTML labels, the
/// diagram an image from a `blob:` address sized by its viewBox, drawn once
/// for every redraw after, and one it can't read left as code with a line
/// saying so; a script that didn't load leaves the code with no such line,
/// loaded again by the next try. Skipped without Node.
#[test]
fn mermaid_blocks_are_drawn_as_pictures_and_loaded_only_when_needed() {
    let script = r##"
const vm = require("vm");
const fs = require("fs");
const path = require("path");
class Node {
  constructor(tag) { this.tagName = tag; this.children = []; this.attrs = {}; this.className = ""; this.text = ""; this.listeners = {};
    const node = this;
    this.classList = { add: (c) => { node.className = (node.className + " " + c).trim(); }, remove() {}, toggle() {} };
  }
  get textContent() { return this.text + this.children.map((c) => c.textContent).join(""); }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  addEventListener(k, f) { this.listeners[k] = f; }
  append(...kids) { this.children.push(...kids); }
  replaceChildren(...kids) { this.children = kids; }
  remove() {}
  all() { return this.children.flatMap((c) => [c, ...c.all()]); }
  querySelector(sel) { return this.all().find((c) => c.className.split(" ").includes(sel.slice(1))) || null; }
}
const esc = (s) => s.replace(/&/g, "&amp;").replace(/</g, "&lt;").replace(/>/g, "&gt;");
const html = (n) => n.tagName === "#text" ? esc(n.text)
  : "<" + n.tagName + (n.className ? ' class="' + n.className + '"' : "")
    + Object.entries(n.attrs).map(([k, v]) => " " + k + '="' + v + '"').join("") + ">"
    + n.children.map(html).join("") + "</" + n.tagName + ">";
const loaded = [];
const configs = [];
const rendered = [];
const head = new Node("head");
const mermaid = {
  initialize: (c) => configs.push(c),
  render: async (id, source) => {
    rendered.push(source);
    if (source.includes("nonsense")) throw new Error("Parse error on line 1");
    return { svg: '<svg viewBox="0 0 240.5 90" width="100%"></svg>' };
  },
};
const ctx = vm.createContext({
  Node,
  document: { head, body: new Node("body"), getElementById: () => null, addEventListener: () => {}, createElement: (t) => new Node(t), createTextNode: (text) => Object.assign(new Node("#text"), { text }) },
  window: { addEventListener: () => {} },
  fetch: () => new Promise(() => {}),
  Blob: class { constructor(parts, opts) { this.text = parts.join(""); this.type = opts.type; } },
  URL: { createObjectURL: (b) => "blob:" + b.type + "," + b.text, revokeObjectURL() {} },
  DOMParser: class { parseFromString(text) {
    const attrs = { viewBox: /viewBox="([^"]*)"/.exec(text)[1] };
    const svg = { getAttribute: (k) => attrs[k] || null, setAttribute: (k, v) => { attrs[k] = v; }, style: { removeProperty() {} }, attrs };
    return { body: { querySelector: (sel) => (sel === "svg" ? svg : null) } };
  } },
  // A box retrying the script waits on nothing here.
  setTimeout: () => 0,
  XMLSerializer: class { serializeToString(svg) { return "svg " + svg.attrs.width + "x" + svg.attrs.height; } },
  console,
});
let unreachable = false;
head.append = (s) => { loaded.push(s.attrs.src); if (unreachable) return s.listeners.error(); ctx.mermaid = mermaid; s.listeners.load(); };
vm.runInContext(fs.readFileSync(path.join(path.dirname(process.argv[1]), "markdown-it.min.js"), "utf8"), ctx);
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
const md = (text) => { ctx.text = text; return vm.runInContext("markdown(text)", ctx); };
const settle = () => new Promise((r) => setTimeout(r, 10));
const good = "```mermaid\nflowchart LR\n  A --> B\n```";
(async () => {
  console.log("plain " + html(md("```rust\nfn main() {}\n```")) + " loaded=" + loaded.length);
  unreachable = true;
  const unloaded = md(good);
  await settle();
  console.log("unloaded " + html(unloaded) + " loaded=" + loaded.length);
  unreachable = false;
  // Tried again once the wait after a missed load has passed.
  vm.runInContext("mermaidMissed.at = 0", ctx);
  const drawing = md(good);
  console.log("drawing " + html(drawing));
  await settle();
  console.log("drawn " + html(drawing) + " loaded=" + loaded.join(","));
  const c = configs[0];
  console.log("config " + [c.securityLevel, c.htmlLabels, c.flowchart.htmlLabels, c.startOnLoad, c.themeVariables.darkMode].join(","));
  const failed = md("```mermaid\nnonsense\n```");
  await settle();
  console.log("failed " + html(failed));
  const again = md(good);
  console.log("again " + html(again) + " rendered=" + rendered.length + " loaded=" + loaded.length);
  process.exit(0);
})();
"##;
    let Some(stdout) = run_app_js(script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    let shot = r#"<div class="diagram"><button class="diagram-shot" aria-label="Show the diagram whole"><img src="blob:image/svg+xml,svg 241x90" alt="A diagram"></img></button></div>"#;
    assert_eq!(
        lines,
        [
            r#"plain <div class="body md"><pre><code>fn main() {}</code></pre></div> loaded=0"#.to_string(),
            r#"unloaded <div class="body md"><div class="diagram"><pre><code>flowchart LR"#.to_string(),
            r#"  A --&gt; B</code></pre></div></div> loaded=1"#.to_string(),
            r#"drawing <div class="body md"><div class="diagram"><pre><code>flowchart LR"#.to_string(),
            r#"  A --&gt; B</code></pre></div></div>"#.to_string(),
            format!(r#"drawn <div class="body md">{shot}</div> loaded=/mermaid.min.js,/mermaid.min.js"#),
            "config strict,false,false,false,true".to_string(),
            r#"failed <div class="body md"><div class="diagram"><pre><code>nonsense</code></pre><div class="diagram-failed">The diagram couldn't be drawn.</div></div></div>"#.to_string(),
            format!(r#"again <div class="body md">{shot}</div> rendered=2 loaded=2"#),
        ],
        "{stdout}"
    );
}

/// A stand-in for the phone app in a tab of its own, marked as the phone
/// app's or not: a process that writes the app's lock with its pid and the
/// build given, then waits, run by a shell that goes on once it ends, as
/// `phone start`'s tab does. Gives its pane and the stand-in's pid.
fn stand_in_app(server: &TestServer, marked: bool, build: &str) -> (String, i64) {
    let lock = server.state.join("phone/lock");
    std::fs::create_dir_all(lock.parent().unwrap()).unwrap();
    let _ = std::fs::remove_file(&lock);
    let app = server.dir.path().join("app.sh");
    std::fs::write(
        &app,
        format!(
            "printf '%s\\n%s\\n%s\\n' $$ '{build}' '0.0.0 (old)' > '{}'\nexec sleep 1000\n",
            lock.display()
        ),
    )
    .unwrap();
    let script = format!("sh '{}'; exec sh", app.display());
    let out = server.ok(&[
        "new-tab",
        "-d",
        "-n",
        "Phone app",
        "--",
        "sh",
        "-c",
        &script,
    ]);
    let pane = out.split_whitespace().nth(1).unwrap().to_string();
    if marked {
        server.ok(&["set", "-t", &pane, "@phone_app", "1"]);
    }
    wait_until(server, "the stand-in's lock", || {
        std::fs::read_to_string(&lock).is_ok_and(|t| t.lines().count() == 3)
    });
    let pid = std::fs::read_to_string(&lock)
        .unwrap()
        .lines()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    (pane, pid)
}

/// The build `phone run` would name for the server's binary.
fn build_of(bin: &std::path::Path) -> String {
    let bin = bin.canonicalize().unwrap();
    let modified = std::fs::metadata(&bin)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    format!("{} {modified}", bin.display())
}

fn alive(pid: i64) -> bool {
    // SAFETY: signal 0 only asks whether the process is there.
    unsafe { libc::kill(pid as libc::pid_t, 0) == 0 }
}

fn pane_pid(server: &TestServer, pane: &str) -> Option<u64> {
    server.list()["sessions"]
        .as_array()?
        .iter()
        .flat_map(|s| s["tabs"].as_array().into_iter().flatten())
        .flat_map(|t| t["panes"].as_array().into_iter().flatten())
        .find(|p| p["id"] == pane)?["pid"]
        .as_u64()
}

fn upgrade(server: &TestServer) {
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
}

#[test]
fn an_upgrade_restarts_the_phone_app_from_another_build_on_its_own() {
    let (server, _bin) = TestServer::start_from_copy();
    common::write_settings(&server.home, json!({"phone": true}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (pane, old) = stand_in_app(&server, true, "/elsewhere/switchboard 1");
    let shell = pane_pid(&server, &pane);

    upgrade(&server);
    wait_until(&server, "the old app stopped", || !alive(old));
    wait_until(&server, "the pane started again", || {
        pane_pid(&server, &pane).is_some_and(|p| Some(p) != shell)
    });
    assert_eq!(
        server.ok(&["show", "-t", &pane, "@phone_app"]).trim(),
        "1",
        "still marked as the phone app's"
    );
    // `phone run` ran there, and with no phone.json didn't start, which
    // its log and the screen say.
    let log = server.state.join("phone/phone.log");
    wait_until(&server, "phone run's log line", || {
        std::fs::read_to_string(&log).is_ok_and(|t| t.contains("phone.json"))
    });
    assert!(
        server
            .log()
            .contains("the phone app was restarted on the new build"),
        "{}",
        server.log()
    );
    let deadline = common::deadline(Duration::from_secs(30));
    while !client
        .screen()
        .iter()
        .any(|l| l.contains("didn't start again on the new build"))
    {
        assert!(Instant::now() < deadline, "no message: {}", server.log());
        std::thread::sleep(Duration::from_millis(100));
    }
}

#[test]
fn an_upgrade_leaves_the_phone_app_alone_on_its_build_outside_its_tab_or_with_it_off() {
    let (server, bin) = TestServer::start_from_copy();
    common::write_settings(&server.home, json!({"phone": true}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let left_alone = |what: &str, pane: &str, pid: i64| {
        let shell = pane_pid(&server, pane);
        upgrade(&server);
        std::thread::sleep(Duration::from_secs(1) * common::patience());
        assert!(alive(pid), "{what}: the app was stopped\n{}", server.log());
        assert_eq!(pane_pid(&server, pane), shell, "{what}");
    };

    let (pane, pid) = stand_in_app(&server, true, &build_of(&bin));
    left_alone("on the server's build", &pane, pid);
    server.ok(&["kill-pane", "-t", &pane]);

    let (pane, pid) = stand_in_app(&server, false, "/elsewhere/switchboard 1");
    left_alone("in an unmarked tab", &pane, pid);
    server.ok(&["kill-pane", "-t", &pane]);

    common::write_settings(&server.home, json!({"phone": false}));
    let (pane, pid) = stand_in_app(&server, true, "/elsewhere/switchboard 1");
    left_alone("with the setting off", &pane, pid);
    assert!(!server.log().contains("restarted on the new build"));
}

/// The composer's field (assets/phone/app.js's `composer`), built in Node
/// over a stand-in document and synced for a message and for "your own
/// answer": plain message text that AutoFill leaves alone, with the
/// keyboard's corrections kept; skipped without Node.
#[test]
fn the_composer_is_message_text_autofill_leaves_alone() {
    let script = r#"
const vm = require("vm");
const fs = require("fs");
class Node {
  constructor(tag) { this.tag = tag; this.attrs = {}; this.kids = []; this.style = {}; this.value = ""; this.classList = { toggle() {} }; }
  setAttribute(k, v) { this.attrs[k] = String(v); }
  addEventListener() {}
  append(kid) { this.kids.push(kid); }
  replaceWith() {}
}
const ctx = vm.createContext({
  Node,
  document: { getElementById: () => null, addEventListener: () => {}, createElement: (tag) => new Node(tag), createTextNode: (t) => new Node("text") },
  window: { addEventListener: () => {} },
  fetch: () => new Promise(() => {}),
  console,
});
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
const box = vm.runInContext("composer()", ctx);
const find = (n) => n.tag === "textarea" ? n : n.kids.map(find).find(Boolean);
for (const prompt of [null, { free: true }]) {
  box.sync({ index: 2, name: "notes", prompt });
  console.log(JSON.stringify(find(box).attrs));
}
"#;
    let Some(stdout) = run_app_js(script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    // A message to the tab, and "your own answer" to its question.
    assert_eq!(lines.len(), 2, "{stdout}");
    for line in lines {
        let attrs: serde_json::Value = serde_json::from_str(line).unwrap();
        assert_eq!(attrs["autocomplete"], "off", "{line}");
        assert_eq!(attrs["name"], "message", "{line}");
        assert_eq!(attrs["autocorrect"], "on", "{line}");
        assert_eq!(attrs["autocapitalize"], "sentences", "{line}");
        assert_eq!(attrs["spellcheck"], "true", "{line}");
    }
}

/// The composer's bar (assets/phone/app.css's `.composer`) gives its text box
/// 8 pt above and below, the home-indicator inset overlapping the space below
/// rather than adding to it (the channel's screen leaving the inset to it), and
/// 8 pt alone while the keyboard is open, where the screen leaves out the inset.
#[test]
fn the_composer_spaces_its_text_box_evenly() {
    let css = std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/phone/app.css"),
    )
    .unwrap();
    let rule = |selector: &str| {
        let start = css
            .find(&format!("\n{selector} {{"))
            .unwrap_or_else(|| panic!("no {selector} rule"));
        let body = &css[start..];
        body[..body.find('}').unwrap()].to_string()
    };
    for (selector, declaration) in [
        (".composer", "padding: var(--s2);"),
        (
            ".composer",
            "padding-bottom: max(var(--s2), var(--inset-bottom) - var(--s2));",
        ),
        (".keyboard .composer", "padding-bottom: var(--s2);"),
        (".screen.channel-screen", "padding-bottom: 0;"),
    ] {
        assert!(
            rule(selector).contains(declaration),
            "{selector}: {}",
            rule(selector)
        );
    }
    assert!(
        rule(".keyboard .screen").contains("padding-bottom: 0;"),
        "{}",
        rule(".keyboard .screen")
    );
}

/// The keyboard's class (assets/phone/app.js's `followKeyboard`), run in
/// Node over a stand-in window: set while the visual viewport is shorter than
/// the window, with the page's top and height following the viewport as it
/// scrolls, and cleared as it grows back; skipped without Node.
#[test]
fn the_keyboard_open_is_told_from_the_visual_viewport() {
    let script = r#"
const vm = require("vm");
const fs = require("fs");
const classes = new Set();
const viewport = { height: 800, offsetTop: 0, listeners: {}, addEventListener(k, f) { (this.listeners[k] ||= []).push(f); } };
const vars = new Map();
const ctx = vm.createContext({
  document: {
    getElementById: () => null,
    addEventListener: () => {},
    documentElement: {
      classList: { toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)) },
      style: { setProperty: (k, v) => vars.set(k, v), removeProperty: (k) => vars.delete(k) },
    },
  },
  window: { addEventListener: () => {}, innerHeight: 800, visualViewport: viewport },
  fetch: () => new Promise(() => {}),
  console,
});
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
const fire = (kind) => { for (const f of viewport.listeners[kind] || []) f(); };
const resize = (height) => { viewport.height = height; fire("resize"); };
const app = () => [...vars].map(([k, v]) => k + ":" + v).join(" ");
console.log("closed=" + classes.has("keyboard") + " " + app());
resize(470.5);
console.log("open=" + classes.has("keyboard") + " " + app());
viewport.offsetTop = 120;
fire("scroll");
console.log("scrolled " + app());
viewport.offsetTop = 0;
resize(800);
console.log("closed again=" + classes.has("keyboard") + " " + app());
"#;
    let Some(stdout) = run_app_js(script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "closed=false ",
            "open=true --viewport-top:0px --viewport-height:470.5px",
            "scrolled --viewport-top:120px --viewport-height:470.5px",
            "closed again=false ",
        ],
        "{stdout}"
    );
}

/// A home-screen app cut short above the home indicator (assets/phone/app.js's
/// `followKeyboard`): marked clipped while the window is shorter than the
/// screen's upright side, and not once it reaches it, run in Node over a
/// stand-in window; skipped without Node.
#[test]
fn a_home_screen_app_cut_short_is_marked_clipped() {
    let script = r#"
const vm = require("vm");
const fs = require("fs");
const classes = new Set();
const vars = new Map();
const viewport = { height: 873, offsetTop: 0, addEventListener() {} };
const win = { addEventListener: () => {}, innerWidth: 430, innerHeight: 873, visualViewport: viewport };
const ctx = vm.createContext({
  document: {
    getElementById: () => null,
    addEventListener: () => {},
    documentElement: {
      classList: { toggle: (c, on) => (on ? classes.add(c) : classes.delete(c)) },
      style: { setProperty: (k, v) => vars.set(k, v), removeProperty: (k) => vars.delete(k) },
    },
  },
  navigator: { standalone: true },
  screen: { width: 430, height: 932 },
  window: win,
  fetch: () => new Promise(() => {}),
  console,
});
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
console.log("short=" + classes.has("clipped"));
win.innerHeight = 932;
viewport.height = 932;
vm.runInContext("followKeyboard()", ctx);
console.log("whole=" + classes.has("clipped"));
"#;
    let Some(stdout) = run_app_js(script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines, ["short=true", "whole=false"], "{stdout}");
}

/// `kill-tab -s`, as a front-end closes a tab: a Claude tab closed and
/// logged, with no notification; another pane refused.
#[test]
fn the_phone_closes_a_claude_tab_and_refuses_any_other() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    server.ok(&["new-tab", "-d", "-n", "plain"]);
    let plain = server.list()["sessions"][0]["tabs"][1]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (code, _, err) = server.run(&["kill-tab", "-t", &plain, "-s", "phone"]);
    assert_eq!(code, 1, "a pane not running Claude");
    assert!(err.contains("isn't running Claude"), "{err}");
    assert_eq!(
        server.list()["sessions"][0]["tabs"]
            .as_array()
            .unwrap()
            .len(),
        2
    );

    let pane = claude_pane(&server);
    let said = server.ok(&["kill-tab", "-t", &pane, "-s", "phone"]);
    assert!(said.starts_with("Closed tab 1 "), "{said}");
    let tabs = server.list()["sessions"][0]["tabs"].clone();
    assert_eq!(tabs.as_array().unwrap().len(), 1, "{tabs}");
    assert_eq!(tabs[0]["panes"][0]["id"], plain.as_str());
    assert!(
        server.log().contains("from your phone: tab 1 (") && server.log().contains("): closed it"),
        "logged: {}",
        server.log()
    );
}

/// The `claude-tab` command, which `new-claude` runs too: a tab opened in
/// the background in a place the list offers, running Claude with the
/// prompt and its pane marked as the tab's Claude; a place not listed and a
/// worktree of someone else's PR checked out untrusted refused.
#[test]
fn the_phone_opens_a_claude_tab_in_a_listed_place_and_refuses_any_other() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let init = |dir: &std::path::Path| {
        std::fs::create_dir_all(dir).unwrap();
        let done = std::process::Command::new("git")
            .args(["init", "-q"])
            .current_dir(dir)
            .status()
            .unwrap();
        assert!(done.success());
    };
    let work = server.home.join("work");
    init(&work);
    // As wtpr --untrusted checks a PR out, in the review folder.
    let review = server.home.join(".cache/switchboard/pr-review/o-r/12345");
    init(&review);
    // A worktree, which M-t's list leaves out but where it is pressed.
    let worktree = work.join(".claude/worktrees/orders");
    std::fs::create_dir_all(&worktree).unwrap();
    let mut worktree_pane = String::new();
    for dir in [&work, &review, &worktree] {
        let out = server.ok(&["new-tab", "-d", "-c", dir.to_str().unwrap()]);
        worktree_pane = out.split_whitespace().nth(1).unwrap().to_string();
    }
    let tabs = || {
        server.list()["sessions"][0]["tabs"]
            .as_array()
            .unwrap()
            .clone()
    };
    assert_eq!(tabs().len(), 4);

    let refused = |place: &str| {
        let (code, _, err) = server.run(&["claude-tab", "-s", "phone", "-c", place, "--", "hi"]);
        assert_eq!(code, 1, "{place} refused");
        err
    };
    let elsewhere = refused("~/elsewhere");
    assert!(elsewhere.contains("isn't among the places"), "{elsewhere}");
    let untrusted = refused("~/.cache/switchboard/pr-review/o-r/12345");
    assert!(untrusted.contains("isn't among the places"), "{untrusted}");
    let from_drawer = refused("~/work/.claude/worktrees/orders");
    assert!(
        from_drawer.contains("isn't among the places"),
        "{from_drawer}"
    );
    assert_eq!(tabs().len(), 4, "nothing opened");

    let out = server.ok(&["claude-tab", "-s", "phone", "-c", "~/work", "--", "fix it"]);
    let parts: Vec<&str> = out.trim_end().split('\t').collect();
    assert_eq!(parts.len(), 3, "{out}");
    let (tab, pane) = (parts[0], parts[1]);
    assert_eq!(parts[2], "`~/work`");
    let opened = tabs()
        .into_iter()
        .find(|t| t["id"] == tab)
        .unwrap_or_else(|| panic!("{tab} opened: {:?}", tabs()));
    assert_eq!(opened["options"]["@claude_pane"], pane);
    assert_eq!(opened["panes"][0]["id"], pane);
    let cwd = opened["panes"][0]["cwd"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    assert!(cwd.ends_with("/home/work"), "{cwd}");
    wait_until(&server, "claude typed with the prompt", || {
        screen(&server, pane).contains("claude --settings '{")
            && screen(&server, pane).contains("}' 'fix it'")
    });
    assert!(
        server.log().contains("from your phone: tab 5 (")
            && server.log().contains("opened it in `~/work`"),
        "logged: {}",
        server.log()
    );
    // Kept as M-t keeps a pick, so it leads M-t's list next time.
    wait_until(&server, "the pick kept", || {
        std::fs::read_to_string(server.state.join("work-recent.json"))
            .is_ok_and(|kept| kept.contains("/home/work\""))
    });

    // The list the phone reads, the pick leading it and the worktree left
    // out from the drawer.
    let listed = server.ok(&["claude-tab", "-s", "phone", "-l"]);
    assert_eq!(listed.lines().next(), Some("~/work"), "{listed}");
    assert!(!listed.contains(".claude/worktrees"), "{listed}");
    let from_tab = server.ok(&["claude-tab", "-s", "phone", "-l", "-p", &worktree_pane]);
    assert!(
        from_tab.contains("~/work/.claude/worktrees/orders\n"),
        "{from_tab}"
    );

    // Asked from the worktree's own tab, the worktree is listed.
    let out = server.ok(&[
        "claude-tab",
        "-s",
        "phone",
        "-c",
        "~/work/.claude/worktrees/orders",
        "-p",
        &worktree_pane,
        "--",
        "go",
    ]);
    assert!(
        out.trim_end()
            .ends_with("`~/work/.claude/worktrees/orders`"),
        "{out}"
    );
}

/// The `remind` command: a typed or offered time sets
/// the tab's reminder, which the sidebar and the phone's tabs show with
/// the time left and its note, and `-c` clears it; a time it can't read
/// is refused in the reminder box's words, as are a pane not running
/// Claude and Settings' "Reminders" off; each set and clear is logged.
#[test]
fn the_phone_sets_and_clears_a_claude_tabs_reminder() {
    let server = TestServer::start_with_settings(r#"{"phone": true}"#);
    let mut client = server.attach(120, 36);
    client.wait_text("$");
    server.ok(&["new-tab", "-d", "-n", "plain"]);
    let plain = server.list()["sessions"][0]["tabs"][1]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (code, _, err) = server.run(&["remind", "-t", &plain, "-s", "phone", "45m"]);
    assert_eq!(code, 1, "a pane not running Claude");
    assert!(err.contains("isn't running Claude"), "{err}");

    let pane = claude_pane(&server);
    let mut phone = Phone::connect(&server);
    let seen = phone.until("the tab", |h| h["tabs"][0].is_object());
    let tab = json!({"type": "tab", "tab": seen["tabs"][0]["id"]});

    let why = refused(phone.run("remind", tab.clone(), &[("when", "soonish")]));
    assert!(
        why.contains("\"soonish\" isn't a time I know. Try 45m"),
        "the box's words: {why}"
    );

    let given = [("when", "45m"), ("words", "check the deploy")];
    let done = said(phone.run("remind", tab.clone(), &given));
    assert!(done.starts_with("Reminder for tab 1 "), "{done}");
    let set = phone.until("the reminder", |h| h["tabs"][0]["reminder"].is_object());
    let remind = &set["tabs"][0]["reminder"];
    assert_eq!(remind["note"], "check the deploy", "{set}");
    assert_eq!(remind["due"], false, "{set}");
    let left = remind["at"].as_i64().unwrap() / 1000 - switchboard::util::now_secs();
    assert!(
        (44 * 60..=45 * 60).contains(&left),
        "45 minutes out: {left}"
    );
    let offers = phone.ask(json!({"type": "offers", "on": tab}));
    let offers = offers["offers"].as_array().unwrap();
    let offered = offers.iter().find(|o| o["action"] == "remind").unwrap();
    let times = offered["choices"]["when"].as_array().unwrap();
    let words: Vec<&str> = times.iter().map(|t| t["value"].as_str().unwrap()).collect();
    assert_eq!(words, switchboard::mission::remind::CHOICES, "{offered}");
    assert!(
        times[0]["detail"].as_str().unwrap().contains(':'),
        "{offered}"
    );
    client.wait_text("remind in 45m");

    // One of the box's times, as the sheet sends a chosen one.
    said(phone.run("remind", tab.clone(), &[("when", "In 3 hours")]));
    let later = phone.until("the later one", |h| {
        h["tabs"][0]["reminder"]["at"].as_i64().unwrap_or(0) > remind["at"].as_i64().unwrap()
    });
    assert_eq!(later["tabs"][0]["reminder"]["note"], "", "no note: {later}");

    let done = said(phone.run("clear-reminder", tab, &[]));
    assert!(
        done.starts_with("Cleared the reminder for tab 1 "),
        "{done}"
    );
    phone.until("it cleared", |h| h["tabs"][0]["reminder"].is_null());
    let log = server.log();
    assert!(log.contains("): Reminder at "), "logged: {log}");
    assert!(log.contains("): Cleared its reminder"), "logged: {log}");

    // Settings' "Reminders" off refuses it, and the phone is told so.
    common::write_settings(&server.home, json!({ "phone": true, "reminders": false }));
    wait_until(&server, "the reminder refused while off", || {
        let (_, _, err) = server.run(&["remind", "-t", &pane, "-s", "phone", "45m"]);
        err.contains("reminders are off in Settings")
    });
    phone.until("it no longer offered", |h| {
        !h["actions"].to_string().contains("remind")
    });
}

/// The `stop` command: Esc pressed in a working Claude
/// pane, as Esc at the computer stops its turn, and logged; refused for an
/// idle Claude and for a pane not running Claude.
#[test]
fn the_phone_stops_a_working_claude_with_esc() {
    let server = TestServer::start_with_settings(r#"{"phone": true}"#);
    let mut client = server.attach(120, 36);
    client.wait_text("$");
    server.ok(&["new-tab", "-d", "-n", "plain"]);
    let plain = server.list()["sessions"][0]["tabs"][1]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (code, _, err) = server.run(&["stop", "-t", &plain, "-s", "phone"]);
    assert_eq!(code, 1, "a pane not running Claude");
    assert!(err.contains("isn't running Claude"), "{err}");

    let pane = claude_pane(&server);
    // A numbered list in Claude's own words, which isn't a prompt to answer.
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "-l",
        &format!("{CLEAR}; printf '1. Plan it\\n2. Build it\\n'; {LISTEN}"),
    ]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    // Printed, so the screen is cleared before the Esc it echoes below.
    wait_until(&server, "the list printed", || {
        screen(&server, &pane)
            .lines()
            .any(|l| l.trim() == "2. Build it")
    });
    let (code, _, err) = server.run(&["stop", "-t", &pane, "-s", "phone"]);
    assert_eq!(code, 1, "an idle Claude");
    assert!(err.contains("its Claude isn't working"), "{err}");

    server.ok(&["set", "-t", &pane, "@agent_state", "working"]);
    let mut phone = Phone::connect(&server);
    phone.until("it to be stopped", |h| {
        h["tabs"][0]["claude"] == "working" && h["panes"][0]["can_stop"] == true
    });
    let on = json!({"type": "pane", "pane": number(&pane)});
    let done = said(phone.run("stop", on, &[]));
    assert!(done.starts_with("Stopped tab 1 "), "{done}");
    wait_until(&server, "Esc pressed in the pane", || {
        screen(&server, &pane).contains("^[")
    });
    let log = server.log();
    assert!(log.contains("from your phone: tab 1 "), "logged: {log}");
    assert!(log.contains("): Stopped"), "logged: {log}");

    // Still working with a permission prompt on screen, as auto mode asks
    // one, Esc would refuse it rather than stop the turn: refused.
    // Ctrl-C can flush what is typed right after it, so the shell is asked
    // until it answers before the prompt is shown.
    server.ok(&["send-keys", "-t", &pane, "C-c"]);
    wait_until(&server, "the shell back after Ctrl-C", || {
        server.ok(&["send-keys", "-t", &pane, "-l", "echo back-$((40+2))"]);
        server.ok(&["send-keys", "-t", &pane, "Enter"]);
        std::thread::sleep(Duration::from_millis(200));
        screen(&server, &pane).contains("back-42")
    });
    show_prompt(&server, &pane);
    // Options on screen with nothing asked are Claude's own words: allowed.
    let said = server.ok(&["stop", "-t", &pane, "-s", "phone"]);
    assert!(said.starts_with("Stopped tab 1 "), "{said}");
    // Asked by auto mode, which leaves the pane working: refused.
    hook(
        &server,
        &pane,
        json!({"hook_event_name": "PermissionRequest", "permission_mode": "auto", "session_id": "s-phone", "tool_name": "Bash", "tool_input": {"command": "ls"}}),
    );
    // Waited for by its own refusal, the one thing the hook brings about.
    wait_until(&server, "the pane marked asked", || {
        let (code, _, err) = server.run(&["stop", "-t", &pane, "-s", "phone"]);
        code == 1 && err.contains("asking something")
    });
    phone.until("it no longer to be stopped", |h| {
        h["panes"][0]["can_stop"] == false
    });
}

/// Claude Code's hook for `pane`'s Claude, its event named in `input`,
/// sent over the socket from the test's process as `switchboard hook`
/// sends it.
fn hook(server: &TestServer, pane: &str, input: Value) {
    let event = input["hook_event_name"].as_str().unwrap().to_string();
    let msg = ClientMsg::Command {
        args: vec!["hook".into(), event],
        cwd: server.dir.path().to_path_buf(),
        pane: Some(pane.to_string()),
        stdin: Some(input.to_string().into_bytes()),
        by_hand: false,
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = switchboard::mux::socket::run_command_at(&server.socket(), &msg, &mut out, &mut err);
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
}

/// The `pin` command: it pins a Claude tab as M-f does,
/// which the sidebar files under Flagged and the phone's tabs
/// say, `-u` unpins it, and a tab pinned with M-f reads as pinned too; a
/// pane not running Claude is refused; each pin and unpin is logged.
#[test]
fn the_phone_pins_and_unpins_a_claude_tab() {
    let server = TestServer::start_with_settings(r#"{"phone": true}"#);
    let mut client = server.attach(120, 36);
    client.wait_text("$");
    server.ok(&["new-tab", "-d", "-n", "plain"]);
    let plain = server.list()["sessions"][0]["tabs"][1]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let (code, _, err) = server.run(&["pin", "-t", &plain, "-s", "phone"]);
    assert_eq!(code, 1, "a pane not running Claude");
    assert!(err.contains("isn't running Claude"), "{err}");

    claude_pane(&server);
    let tab = server.list()["sessions"][0]["tabs"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let mut phone = Phone::connect(&server);
    phone.until("the tab", |h| h["tabs"][0]["flagged"] == false);
    let on = json!({"type": "tab", "tab": number(&tab)});

    said(phone.run("flag", on.clone(), &[]));
    let pinned = phone.until("it flagged", |h| h["tabs"][0]["flagged"] == true);
    assert_eq!(pinned["tabs"][0]["group"], "flagged", "{pinned}");
    assert_eq!(
        server.ok(&["show", "-t", &tab, "@pinned"]).trim(),
        "1",
        "pinned as M-f pins it"
    );
    client.wait_text("⚑");

    said(phone.run("unflag", on, &[]));
    phone.until("it unflagged", |h| h["tabs"][0]["flagged"] == false);
    assert_eq!(server.ok(&["show", "-t", &tab, "@pinned"]).trim(), "");

    let log = server.log();
    assert!(log.contains("): Pinned it"), "logged: {log}");
    assert!(log.contains("): Unpinned it"), "logged: {log}");

    // Pinned in the workspace, the phone reads it as pinned.
    server.ok(&["set", "-t", &tab, "@pinned", "1"]);
    phone.until("it flagged there", |h| h["tabs"][0]["flagged"] == true);
}

/// A page made of plain objects for assets/phone/app.js to run on in Node:
/// its `app` and `body`, the events fired on them and its timers, before the
/// app is loaded.
const PRELUDE: &str = r#"
const vm = require("vm");
const fs = require("fs");
class Node {
  constructor(tag) { this.tag = tag; this.kids = []; this.attrs = {}; this.on = {}; this.className = ""; this.style = {}; this.parent = null; this.value = ""; }
  append(...kids) { for (const k of kids) { k.parent = this; this.kids.push(k); } }
  replaceChildren(...kids) { this.kids = []; this.append(...kids); }
  prepend(...kids) { for (const k of kids) k.parent = this; this.kids.unshift(...kids); }
  get children() { return this.kids; }
  replaceWith(n) { const p = this.parent; if (p) { p.kids[p.kids.indexOf(this)] = n; n.parent = p; } }
  remove() { const p = this.parent; if (p) p.kids = p.kids.filter((k) => k !== this); this.parent = null; }
  setAttribute(k, v) { this.attrs[k] = v; }
  addEventListener(name, f) { (this.on[name] = this.on[name] || []).push(f); }
  removeEventListener() {}
  fire(name, e) {
    let stopped = false;
    const ev = Object.assign({ target: this, clientX: 0, clientY: 0, preventDefault() {}, stopPropagation() { stopped = true; } }, e);
    for (const f of doc.on[name] || []) f(ev);
    if (!stopped) for (const f of this.on[name] || []) f(ev);
  }
  contains(n) { for (; n; n = n.parent) if (n === this) return true; return false; }
  querySelector() { return null; }
  get classList() { const n = this; return { toggle(c, on) { const s = new Set(n.className.split(" ").filter(Boolean)); on ? s.add(c) : s.delete(c); n.className = [...s].join(" "); } }; }
  get text() { return this.kids.map((k) => (k instanceof Node ? k.text : k.data)).join(""); }
  get textContent() { return this.said ?? this.text; }
  set textContent(text) { this.said = text; }
  all(pred) { const out = []; const walk = (n) => { if (!(n instanceof Node)) return; if (pred(n)) out.push(n); n.kids.forEach(walk); }; walk(this); return out; }
}
const app = new Node("div"), body = new Node("body");
const doc = { on: {} };
const timers = [];
let buzzes = 0;
const ctx = vm.createContext({
  Node,
  navigator: { vibrate: () => buzzes++ },
  document: {
    getElementById: () => app,
    body,
    createElement: (t) => new Node(t),
    createTextNode: (data) => ({ data }),
    addEventListener: (name, f) => { (doc.on[name] = doc.on[name] || []).push(f); },
    removeEventListener() {},
  },
  window: { innerHeight: 800, addEventListener() {} },
  history: { replaceState() {} },
  setTimeout: (f) => { timers.push(f); return f; },
  clearTimeout: (f) => { if (timers.includes(f)) timers.splice(timers.indexOf(f), 1); },
  console,
});
"#;

/// The drawer's tab sheet (assets/phone/app.js, board 197), run in Node
/// over a page made of plain objects: a long press on a row opens its
/// tab's sheet rather than the tab, Close tab asks first, only Close closes it, and a tap
/// still opens the tab; skipped without Node.
#[test]
fn a_long_press_opens_a_tabs_menu_and_close_tab_asks_first() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/phone/app.js");
    let script = [PRELUDE, COMPUTER].concat()
        + r#"vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
tell([
    { index: 4, pane: "%4", name: "full titles", state: "done", needs: true, stage: "needs", group: "Needs you", group_tone: "needs", mark: "✓", tone: "passed", words: "finished" },
    { index: 3, pane: "%3", name: "M-d uncommitted", state: "working", stage: "working", group: "Working", group_tone: "working", spins: true, tone: "working", words: "working" },
]);
computer.answer = (m) => (m.type === "ask" ? { type: "offers", offers: [] } : done("Closed tab 4 full titles"));
const row = (n) => app.all((x) => x.attrs["data-pane"] === n)[0];
const options = () => body.all((x) => x.attrs.role === "menuitem").map((x) => x.text);
const button = (label) => body.all((x) => x.tag === "button" && x.text === label)[0];
const out = [];
(async () => {
  // A long press: the menu, and no tab opened by the click after it.
  row("4").fire("pointerdown");
  timers.splice(0).forEach((f) => f && f());
  row("4").fire("pointerup");
  row("4").fire("click");
  out.push("menu=" + options().join(",") + " open=" + vm.runInContext("state.open", ctx) + " buzzes=" + buzzes);
  out.push("sheet=" + body.all((x) => x.className === "box tab-sheet").map((x) => x.attrs["aria-label"]).join());
  // Close tab asks first; No leaves the tab.
  button("Close tab").fire("click");
  out.push("asks=" + body.text.includes("Close tab 4 full titles? [Y/n]") + " posted=" + computer.ran().length);
  const answers = body.all((x) => x.className === "answers")[0].kids.map((k) => k.text + (k.className.includes("lit") ? "*" : ""));
  out.push("answers=" + answers.join(","));
  button("No").fire("click");
  out.push("no=" + computer.ran().length + " menu=" + vm.runInContext("state.menu", ctx));
  // Asked again, Close closes it.
  row("4").fire("contextmenu");
  button("Close tab").fire("click");
  button("Close").fire("click");
  await new Promise((r) => setImmediate(r));
  out.push("closed=" + computer.ran().join(",") + " tabs=" + vm.runInContext("state.tabs.map((t) => t.index).join()", ctx));
  // On a tab still working, Close tab alone; a tap opens the tab.
  row("3").fire("contextmenu");
  out.push("working=" + options().join(",") + " buzzes=" + buzzes);
  button("×").fire("click");
  row("3").fire("pointerdown");
  row("3").fire("pointerup");
  row("3").fire("click");
  out.push("tap=" + vm.runInContext("state.open", ctx));
  // A redraw while a finger is down: lifting it still lets the hold go.
  vm.runInContext("state.open = null; state.tabs.push({ index: 5, pane: \"%5\", name: \"five\", state: \"idle\", stage: \"idle\", group: \"Idle\", mark: \"○\", tone: \"idle\", words: \"idle\" }); render();", ctx);
  row("5").fire("pointerdown");
  vm.runInContext("render()", ctx);
  row("5").fire("pointerup");
  timers.splice(0).forEach((f) => f && f());
  out.push("redrawn=" + vm.runInContext("state.menu", ctx));
  // Android's long press: the context menu while the hold's timer runs buzzes, once.
  row("5").fire("pointerdown");
  row("5").fire("contextmenu");
  timers.splice(0).forEach((f) => f && f());
  out.push("android=" + vm.runInContext("state.menu.pane", ctx) + " buzzes=" + buzzes);
  button("×").fire("click");
  // A tap on the lit row, outside the menu, closes it.
  row("5").fire("contextmenu");
  row("5").fire("pointerdown");
  row("5").fire("pointerup");
  row("5").fire("click");
  out.push("lit row=" + vm.runInContext("state.menu", ctx) + " open=" + vm.runInContext("state.open", ctx));
  // Reminders off: a tab still working offers Pin it and Close tab.
  vm.runInContext("state.reminders = false", ctx);
  row("3").fire("contextmenu");
  out.push("off=" + options().join(","));
  console.log(out.join("\n"));
})();
"#;
    let out = match std::process::Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(&app)
        .output()
    {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return eprintln!("skipped: no node");
        }
        result => result.unwrap(),
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "menu=Mark seen,Pin it,Remind me,Close tab open=null buzzes=1",
            "sheet=Tab 4 full titles",
            "asks=true posted=0",
            "answers=No,Close*",
            "no=0 menu=null",
            "closed=close-tab tab 4 {} tabs=3",
            "working=Pin it,Remind me,Close tab buzzes=1",
            "tap=3",
            "redrawn=null",
            "android=5 buzzes=2",
            "lit row=null open=null",
            "off=Pin it,Close tab",
        ],
        "{stdout}"
    );
}

/// Remind me in the drawer's menu (assets/phone/app.js, board 176), run in
/// Node over a page made of plain objects: offered on every tab, with Clear
/// the reminder before it on a tab with one, whose row shows ⏰ and the time
/// left; its sheet lists the box's times with their clock times, sends a
/// chosen or typed time with the note, keeps open with the computer's words
/// for a time it can't read, and puts Set at the right; skipped without
/// Node.
#[test]
fn remind_me_in_a_tabs_menu_sets_and_clears_its_reminder() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/phone/app.js");
    let script = r#"
${PRELUDE}
const times = [["In 20 minutes", "10:01"], ["In 1 hour", "10:41"], ["In 3 hours", "12:41"], ["Tomorrow at 9:00", "Sun 9:00"], ["Next Monday at 9:00", "Mon 9:00"]];
computer.answer = (m) => {
  if (m.type === "ask") return { type: "offers", offers: [{ action: "remind", choices: { when: times.map(([value, detail]) => ({ value, words: value, detail, group: "" })) } }] };
  if (m.given.when && m.given.when[0] === "soonish") return refuse("\"soonish\" isn't a time I know. Try 45m, 2h, 3pm, 15:30, nov 20 or 2027-01-04 3pm.");
  return done("Reminder for tab 4 full titles at Sun 10:41 AM");
};
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
tell([
    { index: 4, pane: "%4", name: "full titles", state: "done", needs: true, stage: "needs", group: "Needs you", mark: "✓", tone: "passed", words: "finished" },
    { index: 3, pane: "%3", name: "M-d uncommitted", state: "working", wait: "Edit diffview.lua", stage: "working", group: "Working", spins: true, tone: "working", words: "working · Edit diffview.lua", remind: { at: Math.floor(Date.now() / 1000) + 80 * 60, note: "check the deploy", due: false } },
]);
const row = (n) => app.all((x) => x.attrs["data-pane"] === n)[0];
const options = () => body.all((x) => x.attrs.role === "menuitem").map((x) => x.text);
const button = (label) => body.all((x) => x.tag === "button" && x.text === label)[0];
const field = (label) => body.all((x) => x.tag === "input" && x.attrs["aria-label"] === label)[0];
const sheet = () => body.all((x) => x.className === "box sheet")[0];
const tick = () => new Promise((r) => setImmediate(r));
const out = [];
(async () => {
  out.push("row=" + row("3").text);
  row("4").fire("contextmenu");
  out.push("none=" + options().join(","));
  button("Remind me").fire("click");
  await tick();
  out.push("sheet=" + sheet().attrs["aria-label"]);
  out.push("times=" + body.all((x) => x.attrs.role === "radio").map((x) => x.text).join(","));
  out.push("answers=" + body.all((x) => x.className === "answers")[0].kids.map((k) => k.text + (k.className.includes("lit") ? "*" : "")).join(","));
  field("Or type a time").value = "soonish";
  button("Set").fire("click");
  await tick();
  out.push("refused=" + body.all((x) => x.className === "refused")[0].text + " open=" + !!sheet());
  body.all((x) => x.attrs.role === "radio" && x.text.startsWith("In 1 hour"))[0].fire("click");
  field("What for").value = "check the deploy";
  button("Set").fire("click");
  await tick();
  out.push("set=" + computer.ran().pop() + " open=" + !!sheet());
  row("3").fire("contextmenu");
  out.push("one=" + options().join(","));
  button("Remind me").fire("click");
  out.push("change=" + sheet().attrs["aria-label"] + " note=" + field("What for").value);
  button("Cancel").fire("click");
  row("3").fire("contextmenu");
  button("Clear the reminder").fire("click");
  await tick();
  out.push("cleared=" + computer.ran().pop());
  console.log(out.join("\n"));
})();
"#
    .replace("${PRELUDE}", &[PRELUDE, COMPUTER].concat());
    let out = match std::process::Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(&app)
        .output()
    {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return eprintln!("skipped: no node");
        }
        result => result.unwrap(),
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "row=⠹3M-d uncommittedworking · Edit diffview.lua⏰ in 1h 20m · check the deploy",
            "none=Mark seen,Pin it,Remind me,Close tab",
            "sheet=Remind me about tab 4 full titles",
            "times=In 20 minutes10:01,In 1 hour10:41,In 3 hours12:41,Tomorrow at 9:00Sun 9:00,Next Monday at 9:00Mon 9:00",
            "answers=Cancel,Set*",
            "refused=\"soonish\" isn't a time I know. Try 45m, 2h, 3pm, 15:30, nov 20 or 2027-01-04 3pm. open=true",
            r#"set=remind tab 4 {"when":["In 1 hour"],"words":["check the deploy"]} open=false"#,
            "one=Pin it,Clear the reminder,Remind me,Close tab",
            "change=Change the reminder for tab 3 M-d uncommitted note=check the deploy",
            r#"cleared=clear-reminder tab 3 {}"#,
        ],
        "{stdout}"
    );
}

/// Pin it in the drawer's menu (assets/phone/app.js), run in Node over a
/// page made of plain objects: Pin it on a tab not pinned, Unpin it on one
/// that is, each posting whether to pin without asking first; a pinned tab
/// is under Flagged, after Needs you, with the flag in place of its mark,
/// in the server's order, as the sidebar ranks them; skipped
/// without Node.
#[test]
fn pin_it_in_a_tabs_menu_pins_and_unpins_it() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/phone/app.js");
    let script = r#"
${PRELUDE}
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
tell([
    { index: 6, pane: "%6", name: "deploy", state: "waiting", needs: true, pinned: false, remind: { at: 1, note: "", due: true }, stage: "needs", group: "Needs you", mark: "◷", tone: "needs", words: "waiting on you" },
    { index: 4, pane: "%4", name: "full titles", state: "waiting", needs: true, pinned: false, stage: "needs", group: "Needs you", mark: "●", tone: "needs", words: "waiting on you" },
    { index: 3, pane: "%3", name: "M-d uncommitted", state: "idle", needs: true, pinned: true, stage: "flagged", group: "Flagged", badge: "flagged", words: "idle for 2h" },
    { index: 5, pane: "%5", name: "five", state: "working", needs: false, pinned: false, stage: "working", group: "Working", spins: true, tone: "working", words: "working" },
]);
const row = (n) => app.all((x) => x.attrs["data-pane"] === n)[0];
const options = () => body.all((x) => x.attrs.role === "menuitem").map((x) => x.text);
const button = (label) => body.all((x) => x.tag === "button" && x.text === label)[0];
const tick = () => new Promise((r) => setImmediate(r));
const out = [];
(async () => {
  out.push("groups=" + JSON.stringify(vm.runInContext("groups([]).map((g) => [g.name, g.tabs.map((t) => t.index)])", ctx)));
  out.push("rows=" + row("3").text + " | " + row("4").text);
  row("3").fire("contextmenu");
  out.push("pinned=" + options().join(","));
  button("Unpin it").fire("click");
  await tick();
  out.push("unpin=" + computer.ran().pop() + " menu=" + vm.runInContext("state.menu", ctx));
  row("5").fire("contextmenu");
  out.push("not=" + options().join(","));
  button("Pin it").fire("click");
  await tick();
  out.push("pin=" + computer.ran().pop() + " menu=" + vm.runInContext("state.menu", ctx));
  console.log(out.join("\n"));
})();
"#
    .replace("${PRELUDE}", &[PRELUDE, COMPUTER].concat());
    let out = match std::process::Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(&app)
        .output()
    {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return eprintln!("skipped: no node");
        }
        result => result.unwrap(),
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            r#"groups=[["Needs you",[6,4]],["Flagged",[3]],["Working",[5]]]"#,
            "rows=⚑3M-d uncommittedidle for 2h | ●4full titleswaiting on you",
            "pinned=Unpin it,Remind me,Close tab",
            r#"unpin=unflag tab 3 {} menu=null"#,
            "not=Pin it,Remind me,Close tab",
            r#"pin=flag tab 5 {} menu=null"#,
        ],
        "{stdout}"
    );
}

/// A tab's sheet (assets/phone/app.js, board 197), run in Node over a page
/// made of plain objects: a long press on a finished tab's row shows its
/// last turn, read from the channel's route, above its options; on a
/// working tab a new step reaches the open sheet, read again as the
/// stream's step (`doing`) changes with the turn's words the same, the
/// working mark on it; on a tab that asks the
/// turn ends with its question, read only; a tap on the turn, and Enter on
/// it, open the tab's channel; skipped without Node.
#[test]
fn a_tabs_sheet_shows_its_last_turn_follows_it_and_opens_the_channel() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/phone/app.js");
    let script = r#"
${PRELUDE}
const now = Date.now();
const turnsOf = {
  "4": [
    { who: "you", text: "An older ask", at: now },
    { who: "claude", text: "An older reply", at: now },
    { who: "you", text: "Show the full title", at: now },
    { who: "tool", text: "Read header.rs", at: now },
    { who: "claude", text: "The header draws the whole title now.", at: now },
  ],
  "1": [
    { who: "you", text: "Plan the parity check", at: now },
    { who: "tool", text: "Read fork.rs", at: now },
  ],
  "6": [
    { who: "you", text: "Review PR 41", at: now },
    { who: "claude", text: "The redraw test can time either.", at: now },
  ],
};
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
const tabs = () => [
  { index: 4, pane: "%4", name: "full titles", state: "done", needs: true, stage: "needs", group: "Needs you", mark: "✓", tone: "passed", words: "finished", turn: { prompt: "Show the full title", at: now } },
  { index: 6, pane: "%6", name: "review PR 41", state: "waiting", needs: true, stage: "needs", group: "Needs you", mark: "●", tone: "needs", words: "asks", turn: { prompt: "Review PR 41", at: now },
    prompt: { id: "p", question: "Which fixture should it time?", options: [{ n: 1, label: "notes-400" }, { n: 2, label: "notes-big" }, { n: 3, label: "Type something" }], free: 3 } },
  { index: 1, pane: "%1", name: "planning", state: "working", stage: "working", group: "Working", spins: true, tone: "working", words: "working", turn: { prompt: "Plan the parity check", at: 1 }, doing: { tool: "Read", arg: "fork.rs" } },
];
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
tell(tabs());
const send = (n) => talk(Number(n), turnsOf[n]);
const row = (n) => app.all((x) => x.attrs["data-pane"] === n)[0];
const sheet = () => body.all((x) => x.className === "box tab-sheet")[0];
const turn = () => body.all((x) => x.className === "turn")[0];
const lines = () => turn().kids.map((k) => k.text).join(" | ");
const options = () => body.all((x) => x.attrs.role === "menuitem").map((x) => x.text);
const tick = () => new Promise((r) => setImmediate(r));
const out = [];
(async () => {
  row("4").fire("contextmenu");
  await tick();
  out.push("reading=" + lines());
  send("4");
  out.push("sheet=" + sheet().attrs["aria-label"] + " follows=" + computer.follows.join("|"));
  out.push("finished=" + lines());
  out.push("options=" + options().join(","));
  out.push("button=" + turn().attrs.role + " " + turn().attrs.tabindex + " " + turn().attrs["aria-label"]);
  turn().fire("click");
  await tick();
  out.push("tap=" + vm.runInContext("state.open + ' ' + state.menu", ctx));
  vm.runInContext("toDrawer()", ctx);
  row("1").fire("contextmenu");
  await tick();
  send("1");
  out.push("working=" + lines() + " running=" + body.all((x) => x.className === "tool running").length);
  turnsOf["1"] = turnsOf["1"].concat([{ who: "tool", text: "Bash: switchboard watch-note", at: now }]);
  send("1");
  out.push("followed=" + lines() + " open=" + !!sheet() + " running=" + body.all((x) => x.className === "tool running").map((x) => x.text).join());
  row("1").fire("click");
  row("6").fire("contextmenu");
  await tick();
  send("6");
  out.push("asks=" + lines());
  turn().fire("keydown", { key: "Enter" });
  await tick();
  out.push("enter=" + vm.runInContext("state.open + ' ' + state.menu", ctx));
  // A drag down on its top past the line, a tap above it, and Escape each close it; a short drag leaves it.
  vm.runInContext("toDrawer()", ctx);
  const top = () => body.all((x) => x.className === "sheet-top")[0];
  const closed = () => vm.runInContext("state.menu === null", ctx);
  row("4").fire("contextmenu");
  top().fire("pointerdown", { clientY: 100 });
  top().fire("pointermove", { clientY: 130 });
  top().fire("pointerup", { clientY: 130 });
  const short = closed();
  top().fire("pointerdown", { clientY: 100 });
  top().fire("pointermove", { clientY: 300 });
  top().fire("pointerup", { clientY: 300 });
  const dragged = closed();
  row("4").fire("contextmenu");
  const veil = body.all((x) => x.className === "veil")[0];
  veil.fire("click", { target: veil });
  const tapped = closed();
  row("4").fire("contextmenu");
  row("4").fire("keydown", { key: "Escape" });
  out.push("closes=" + [short, dragged, tapped, closed()].join(","));
  console.log(out.join("\n"));
})();
"#
    .replace("${PRELUDE}", &[PRELUDE, COMPUTER].concat());
    let out = match std::process::Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(&app)
        .output()
    {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return eprintln!("skipped: no node");
        }
        result => result.unwrap(),
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "reading=Reading its last turn…",
            "sheet=Tab 4 full titles follows=4",
            "finished=YYounowShow the full title | Read header.rs | CClaudenowThe header draws the whole title now.",
            "options=Mark seen,Pin it,Remind me,Close tab",
            "button=button 0 Open tab 4's channel",
            "tap=4 null",
            "working=YYounowPlan the parity check | ⠹ Read fork.rs running=1",
            "followed=YYounowPlan the parity check | Read fork.rs | ⠹ Bash: switchboard watch-note open=true running=⠹ Bash: switchboard watch-note",
            "asks=YYounowReview PR 41 | CClaudenowThe redraw test can time either. | ● Waiting on youWhich fixture should it time?notes-400 · notes-bigAnswer in the channel ›",
            "enter=6 null",
            "closes=false,true,true,true",
        ],
        "{stdout}"
    );
}

/// The tab's name at the top of a channel (assets/phone/app.js's `title`),
/// run in Node over a stand-in for the page; skipped without Node.
#[test]
fn a_tap_on_a_long_tab_name_shows_it_whole_until_another_tab_opens() {
    let app = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/phone/app.js");
    // Only what `el` and `title` touch of the page, each element as wide as
    // its test says, and the page's start left waiting on a fetch that never
    // answers.
    let script = r#"
const vm = require("vm");
const fs = require("fs");
class Node { constructor() { this.kids = []; } append(...k) { this.kids.push(...k); } }
class Element extends Node {
  constructor() { super(); this.attrs = {}; this.on = {}; this.className = ""; this.scrollWidth = 0; this.clientWidth = 0; }
  setAttribute(k, v) { this.attrs[k] = v; }
  getAttribute(k) { return this.attrs[k]; }
  addEventListener(k, f) { this.on[k] = f; }
}
const ctx = vm.createContext({
  Node,
  document: {
    getElementById: () => null,
    addEventListener: () => {},
    createElement: () => new Element(),
    createTextNode: (t) => Object.assign(new Node(), { text: t }),
  },
  window: { addEventListener: () => {} },
  history: { replaceState: () => {} },
  location: { hash: "" },
  fetch: () => new Promise(() => {}),
  console,
});
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`
  var button;
  var draws = 0;
  state.tabs = [
    { index: 2, pane: "%2", name: "a name far too long for the one line at the top of the phone", state: "idle" },
    { index: 3, pane: "%3", name: "short", state: "idle" },
  ];
  render = () => { draws++; button = title(state.tabs[0]); };
  var look = () => button.className + " " + button.getAttribute("aria-expanded");
  var tap = (wide, room) => { button.scrollWidth = wide; button.clientWidth = room; button.on.click(); };
`, ctx);
const run = (code) => console.log(vm.runInContext(code, ctx));
run(`button = title(state.tabs[0]); look()`);
// A name that fits: nothing changes.
run(`tap(100, 100); look() + " " + draws`);
run(`tap(300, 100); look()`);
// A redraw, as when a message arrives, keeps it whole.
run(`render(); look()`);
run(`tap(100, 100); look()`);
run(`tap(300, 100); openTab(number(state.tabs[1])); button = title(state.tabs[1]); look()`);
"#;
    let out = match std::process::Command::new("node")
        .arg("-e")
        .arg(script)
        .arg(&app)
        .output()
    {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return eprintln!("skipped: no node");
        }
        result => result.unwrap(),
    };
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "title false",
            "title false 0",
            "title whole true",
            "title whole true",
            "title false",
            "title false",
        ],
        "{stdout}"
    );
}

/// assets/phone/sw.js run in Node with its caches and clients stood in for,
/// for the scripts that tap a push: `tap(tab)` taps one, `windows` are the
/// open pages it finds, `opened` the windows it opened, `listeners` its
/// events.
const TAP_WORKER: &str = r#"
const vm = require("vm");
const fs = require("fs");
const path = require("path");
// The stream, as it is opened: the tabs, unless the computer is out of reach.
const STREAM = `
  render = () => {};
  firstTabs = async () => bring();
  listen = () => { if (bring()) tabsRead(); };
  bring = () => {
    if (tabsFail()) return false;
    state.tabs = [{ pane: "%7" }, { pane: "%9" }];
    return (state.live = isFresh = true);
  };
`;
const later = (f, ms) => { const t = setTimeout(f, ms); t.unref(); return t; };
const settle = () => new Promise((r) => setTimeout(r, 50));

// The worker: its caches, clients and events stood in for.
const listeners = {};
const stores = new Map();
const opened = [];
const sent = [];
let windows = [];
const worker = vm.createContext({
  self: {
    addEventListener: (type, fn) => (listeners[type] = fn),
    location: { origin: "https://phone" },
    clients: {
      matchAll: async () => windows,
      openWindow: async (url) => opened.push(url),
    },
  },
  caches: {
    open: async (name) => {
      if (!stores.has(name)) stores.set(name, new Map());
      const store = stores.get(name);
      return {
        put: async (key, res) => store.set(key, await res.text()),
        match: async (key) => (store.has(key) ? new Response(store.get(key)) : undefined),
        delete: async (key) => store.delete(key),
      };
    },
    keys: async () => [...stores.keys()],
  },
  Response,
  console,
});
vm.runInContext(fs.readFileSync(path.join(path.dirname(process.argv[1]), "sw.js"), "utf8"), worker);
const tap = async (tab) => {
  const waits = [];
  listeners.notificationclick({ notification: { close() {}, data: { tab } }, waitUntil: (p) => waits.push(p) });
  await Promise.all(waits);
};
"#;

/// A tapped push (assets/phone/sw.js's `notificationclick`) and the page
/// asking for its tab as it starts, comes back or is told (assets/phone/app.js's
/// `start`, `cameBack` and `offerPush`),
/// the worker and the page each run in Node with the browser stood in for;
/// skipped without Node.
#[test]
fn a_tapped_pushs_tab_opens_once_as_the_page_comes_back() {
    let script = [TAP_WORKER, r#"
// The page, its worker the one above.
let now = Date.now();
let tabsFail = false;
const pageListeners = {};
const controller = {
  postMessage: (data, ports) => listeners.message({ data, ports: ports || [], waitUntil: () => {} }),
};
const serviceWorker = {
  controller,
  register: async () => ({}),
  addEventListener: (type, fn) => (pageListeners[type] = fn),
};
const answer = (body) => Promise.resolve({ ok: true, status: 200, json: async () => body });
const page = vm.createContext({
  document: { getElementById: () => null, addEventListener: () => {}, visibilityState: "visible" },
  window: { addEventListener: () => {}, PushManager: {} },
  location: { hash: "" },
  history: { replaceState: () => {} },
  navigator: { serviceWorker },
  Notification: { permission: "denied" },
  fetch: (url) =>
    url === "/api/me"
      ? answer({ paired: true })
      : new Promise(() => {}),
  MessageChannel,
  setTimeout: later,
  clearTimeout,
  console,
});
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), page);
page.tabsFail = () => tabsFail;
vm.runInContext(STREAM, page);
vm.runInContext(`Date.now = () => globalThis.now();`, page);
page.now = () => now;
const openIn = async (open, run) => {
  vm.runInContext(`state.open = ${JSON.stringify(open)};`, page);
  run();
  await settle();
  return String(vm.runInContext("state.open", page));
};
const backOn = (open) => openIn(open, () => page.cameBack());

(async () => {
  await settle(); // the page's own start, with nothing tapped
  // Closed, and the tabs not read as it starts: the tab waits for the next
  // coming back rather than being lost.
  await tap("7");
  console.log("opened=" + opened.join(","));
  tabsFail = true;
  console.log("unread=" + (await openIn("9", () => page.start())));
  tabsFail = false;
  console.log("back=" + (await backOn("9")));
  // Taken once: coming back again stays where it is.
  console.log("again=" + (await backOn("9")));
  // In the background: the window focused, told, and sent to the tab.
  const told = [];
  let posted = null;
  windows = [{ focus: async () => {}, postMessage: (m) => told.push((posted = m).open), navigate: async (url) => told.push(url) }];
  await tap("7");
  console.log("told=" + told.join(","));
  // The page running: the message opens it, and coming back after doesn't again.
  console.log("message=" + (await openIn("9", () => pageListeners.message({ data: posted }))));
  console.log("after=" + (await backOn("9")));
  // A page the worker doesn't control: the tab the message names, which the
  // worker, asked later, doesn't hand out again.
  await tap("7");
  serviceWorker.controller = null;
  console.log("uncontrolled=" + (await openIn("9", () => pageListeners.message({ data: posted }))));
  serviceWorker.controller = controller;
  console.log("afterUncontrolled=" + (await backOn("9")));
  // Coming back with the tabs not read: left, never taken against the tabs
  // held, and opened once the stream brings them.
  await tap("7");
  tabsFail = true;
  console.log("failedBack=" + (await backOn("9")));
  tabsFail = false;
  console.log("stream=" + (await openIn("9", () => vm.runInContext("tabsRead()", page))));
  // Tapped over a minute ago: left alone.
  await tap("7");
  now += 61000;
  console.log("old=" + (await backOn("9")));
  // A tab since closed: the drawer.
  now = Date.now();
  await tap("5");
  console.log("closed=" + (await backOn("9")));
})();
"#]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "opened=/#7",
            "unread=9",
            "back=7",
            "again=9",
            "told=7,/#7",
            "message=7",
            "after=9",
            "uncontrolled=7",
            "afterUncontrolled=9",
            "failedBack=9",
            "stream=7",
            "old=9",
            "closed=null",
        ],
        "{stdout}"
    );
}

/// Pages of assets/phone/app.js in Node for the scripts that tap a push,
/// after TAP_WORKER: `newPage()` starts one at the shared `location`, which
/// `history.replaceState` changes and whose `reload()` ends that page (its
/// requests answer nothing more) and records the address it reloaded at;
/// the session's storage outlives a reload; `reports` holds each tapped
/// push's outcome a page sent the computer; `pageListeners` the last page's
/// worker messages; `ahead` moves the pages' clock on; `controller` is the worker, put back on `serviceWorker`
/// as a test likes.
const TAP_PAGES: &str = r##"
let ahead = 0; // how far the pages' clock is ahead of the worker's
const reports = [];
const reloads = [];
const session = new Map();
const location = { hash: "", reload: () => reloads.push(location.hash) };
const controller = {
  postMessage: (data, ports) => listeners.message({ data, ports: ports || [], waitUntil: () => {} }),
};
const pageListeners = {};
const serviceWorker = {
  controller,
  register: async () => ({}),
  addEventListener: (type, fn) => (pageListeners[type] = fn),
};
const answer = (body) => Promise.resolve({ ok: true, status: 200, json: async () => body });
function newPage() {
  const self = { ended: false };
  const fetch = (url, options) => {
    if (self.ended) return new Promise(() => {});
    const tap = options && options.headers && options.headers["X-Switchboard-Tap"];
    if (tap) reports.push(tap);
    if (url === "/api/me") return answer({ paired: true, build: "dev" });
    return new Promise(() => {});
  };
  const page = vm.createContext({
    document: { getElementById: () => null, addEventListener: () => {}, visibilityState: "visible" },
    window: { addEventListener: () => {}, PushManager: {} },
    location: {
      get hash() { return location.hash; },
      reload: () => { self.ended = true; location.reload(); },
    },
    history: { replaceState: (_, __, url) => { if (!self.ended) location.hash = url === "#" ? "" : url; } },
    navigator: { serviceWorker },
    Notification: { permission: "denied" },
    sessionStorage: {
      getItem: (k) => (session.has(k) ? session.get(k) : null),
      setItem: (k, v) => session.set(k, String(v)),
      removeItem: (k) => session.delete(k),
    },
    fetch,
    MessageChannel,
    setTimeout: later,
    clearTimeout,
    console,
  });
  vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), page);
  page.tabsFail = () => false;
  vm.runInContext(STREAM, page);
  vm.runInContext(`busy = () => false; redrawBuildLine = () => {};`, page);
  vm.runInContext(`Date.now = () => globalThis.now();`, page);
  page.now = () => Date.now() + ahead;
  return page;
}
const openNow = (page) => String(vm.runInContext("state.open", page));
// The open page, sent to the tab by a tap: its message lost, as a frozen
// page's is, and its address changed.
const backgrounded = [{ focus: async () => {}, postMessage: () => {}, navigate: async (url) => (location.hash = url.slice(1)) }];
"##;

/// A push tapped with the app in the background (assets/phone/sw.js's
/// `notificationclick`, then the page coming back, assets/phone/app.js's
/// `cameBack`): with a new build waiting, the reload keeps the address the
/// worker sent the page to and carries the tap, so the page after it opens
/// the tab even when the worker's answer is lost; without one, the page
/// opens it from what the worker kept. Each tap's outcome is told to the
/// computer once and written to phone.log (src/phone/tap.rs), a tap for a
/// tab since closed showing the drawer, one over a minute old changing
/// nothing, and the address a tab closed under the page left no tap;
/// skipped without Node.
#[test]
fn a_push_tapped_in_the_background_opens_its_tab_through_a_reload_and_is_logged() {
    let script = [
        TAP_WORKER,
        TAP_PAGES,
        r##"
(async () => {
  windows = backgrounded;
  location.hash = "#9";
  let page = newPage();
  await settle();
  console.log("start=" + openNow(page));

  // A new build waiting: the reload keeps the worker's address and the tap.
  await tap("7");
  vm.runInContext("reloadWanted = true", page);
  page.cameBack();
  console.log("reloaded at=" + reloads.join(","));
  // The page after it, its worker's answer lost as a new worker takes over.
  serviceWorker.controller = null;
  page = newPage();
  await settle();
  console.log("after reload=" + openNow(page));
  serviceWorker.controller = controller;
  pageListeners.controllerchange();
  await settle();
  // The worker, asked again later, has the same tap, which opens nothing again.
  vm.runInContext(`openTab("9")`, page);
  page.cameBack();
  await settle();
  console.log("again=" + openNow(page));
  // Told once a worker controlled the page, the worker kept nothing, so the
  // page after another reload opens nothing again.
  page = newPage();
  await settle();
  console.log("next page=" + openNow(page));

  // No new build: the worker's kept tap.
  await tap("7");
  page.cameBack();
  await settle();
  console.log("no build=" + openNow(page));

  // A tab since closed, and a tap over a minute old.
  await tap("5");
  page.cameBack();
  await settle();
  console.log("closed=" + openNow(page));
  // The tab open closing under the page leaves its address, which is no tap.
  vm.runInContext(`openTab("7"); state.open = null;`, page);
  page.cameBack();
  await settle();
  console.log("closed under it=" + openNow(page));
  // Going back to a step the page wrote itself is no tap either.
  vm.runInContext(`openTab("9")`, page);
  page.history.state = { own: true };
  location.hash = "#7";
  page.cameBack();
  await settle();
  page.history.state = null;
  location.hash = "#9";
  console.log("back a step=" + openNow(page));
  vm.runInContext(`openTab("9")`, page);
  await tap("7");
  ahead = 61000;
  page.cameBack();
  await settle();
  console.log("old=" + openNow(page) + " at " + location.hash);
  // Coming back again opens nothing from the address it left.
  page.cameBack();
  await settle();
  console.log("old again=" + openNow(page));
  // Over a minute old with a new build waiting: the page after the reload
  // stays on the tab it had open.
  await tap("7");
  vm.runInContext("reloadWanted = true", page);
  page.cameBack();
  page = newPage();
  await settle();
  console.log("old reload=" + openNow(page));
  for (const report of reports) console.log("report " + report);
})();
"##,
    ]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let (reports, lines): (Vec<&str>, Vec<&str>) =
        stdout.lines().partition(|l| l.starts_with("report "));
    assert_eq!(
        lines,
        [
            "start=9",
            "reloaded at=#7",
            "after reload=7",
            "again=9",
            "next page=9",
            "no build=7",
            "closed=null",
            "closed under it=null",
            "back a step=9",
            "old=9 at #9",
            "old again=9",
            "old reload=9",
        ],
        "{stdout}"
    );
    let reports: Vec<&str> = reports
        .iter()
        .map(|r| r.trim_start_matches("report "))
        .collect();
    assert_eq!(
        reports,
        [
            "tab=7&kept=no&worker=none&did=opened",
            "tab=7&kept=yes&worker=dev&did=opened",
            "tab=5&kept=yes&worker=dev&did=drawer",
            "tab=7&kept=yes&worker=dev&did=old",
            "tab=7&kept=yes&worker=dev&did=old",
        ],
        "{stdout}"
    );

    // Each as the server writes it.
    let dir = std::env::temp_dir().join(format!("sb-phone-taps-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for report in &reports {
        assert!(switchboard::phone::tap::log_in(&dir, "phone", report));
    }
    let log = std::fs::read_to_string(dir.join("phone.log")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let said: Vec<&str> = log
        .lines()
        .map(|l| l.splitn(3, ' ').nth(2).unwrap())
        .collect();
    assert_eq!(
        said,
        [
            "phone tapped a push for tab 7: the page opened the tab; its service worker (none) kept nothing",
            "phone tapped a push for tab 7: the page opened the tab; its service worker (dev) kept the tap",
            "phone tapped a push for tab 5: the page showed the drawer, since the tab isn't open any more; its service worker (dev) kept the tap",
            "phone tapped a push for tab 7: the page left it, since it was tapped over a minute before; its service worker (dev) kept the tap",
            "phone tapped a push for tab 7: the page left it, since it was tapped over a minute before; its service worker (dev) kept the tap",
        ],
        "{log}"
    );
}

// ── The app's connections (src/phone/relay.rs) ──

/// Behind the `net` feature, as the relay is.
#[cfg(feature = "net")]
mod relayed {
    use super::*;
    use std::sync::Arc;
    use switchboard::phone::relay::{self, Standing, Streams};
    use switchboard_protocol::action::Target;
    use switchboard_protocol::frontend::Wanted;
    use switchboard_protocol::state::{ClaudeState, Part};
    use tokio::sync::mpsc;

    /// The next event of an app's stream `is_it` takes.
    async fn event(from: &mut mpsc::Receiver<String>, is_it: impl Fn(&Value) -> bool) -> Value {
        let until = common::deadline(Duration::from_secs(15));
        loop {
            let next = tokio::time::timeout_at(until.into(), from.recv());
            let text = next.await.expect("an event in time").expect("the stream");
            let event: Value = serde_json::from_str(&text).unwrap();
            if is_it(&event) {
                return event;
            }
        }
    }

    fn message(event: &Value, kind: &str) -> Option<Value> {
        let mut messages = event["messages"].as_array()?.iter();
        messages.find(|m| m["type"] == kind).cloned()
    }

    /// With no app open, the process's own connection says what the tabs
    /// were and are as one starts to wait, which a push goes out for.
    #[tokio::test(flavor = "multi_thread")]
    async fn a_tab_that_starts_waiting_is_known_with_no_app_open() {
        let server = started();
        let pane = claude_pane(&server);
        let standing = Arc::new(Standing::new(server.socket()));
        let (tell, mut told) = mpsc::unbounded_channel();
        let follows = standing.clone();
        let task = tokio::spawn(async move {
            let changed = |was: &[_], is: &[_]| drop(tell.send((was.to_vec(), is.to_vec())));
            follows.follow(changed).await;
        });
        let until = common::deadline(Duration::from_secs(15));
        while standing.lists(number(&pane)) != Some(true) {
            assert!(Instant::now() < until, "the tab listed");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        server.ok(&["set", "-t", &pane, "@agent_state", "waiting"]);
        loop {
            let next = tokio::time::timeout_at(until.into(), told.recv());
            let (was, is) = next.await.expect("the change in time").unwrap();
            let started = switchboard::phone::web::started_waiting(&was, &is);
            if let [tab] = &started[..] {
                assert_eq!(tab.claude, ClaudeState::Waiting);
                break;
            }
        }
        task.abort();
    }

    /// An app's stream brings its own welcome and parts and answers what it
    /// says; opened again with what it holds, only what it missed.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_app_back_on_its_stream_is_sent_only_what_it_missed() {
        let server = started();
        let pane = claude_pane(&server);
        let streams = Arc::new(Streams::default());
        let open = |last: Value| {
            let place = streams.open("phone").unwrap();
            let name = place.name.clone();
            let opening = json!({"parts": [{"type": "tabs"}], "last": last});
            let opening = serde_json::from_value(opening).unwrap();
            let (give, from) = mpsc::channel(16);
            let beside = || ("build".to_string(), true);
            tokio::spawn(relay::feed(
                server.socket(),
                place,
                opening,
                give,
                beside,
                || true,
            ));
            (name, from)
        };

        let (name, mut from) = open(Value::Null);
        let first = event(&mut from, |_| true).await;
        assert_eq!(first["stream"], name.as_str());
        assert_eq!(first["build"], "build");
        let mut run = String::new();
        let state = event(&mut from, |e| message(e, "state").is_some()).await;
        if let Some(welcome) = message(&state, "welcome") {
            run = welcome["run"].as_str().unwrap().to_string();
        }
        assert!(!run.is_empty(), "welcomed with its parts: {state}");
        let ask = FrontendMessage::Ask {
            request: RequestId(5),
            wanted: Wanted::Offers {
                on: Target::Nothing,
            },
        };
        assert_eq!(streams.say(&name, "phone", ask), Ok(()));
        let told = event(&mut from, |e| message(e, "reply").is_some()).await;
        assert_eq!(message(&told, "reply").unwrap()["request"], 5);
        drop(from);

        // Something changes while the phone is away.
        server.ok(&["set", "-t", &pane, "@agent_state", "waiting"]);
        let change = message(&state, "state").unwrap()["change"].clone();
        let last = json!({"run": run, "change": change, "parts": [Part::Tabs]});
        let (_name, mut from) = open(last);
        let is_waiting = |m: &Value| m["to"]["tab"]["claude"] == "waiting";
        let until = common::deadline(Duration::from_secs(15));
        loop {
            assert!(Instant::now() < until, "the change it missed");
            let missed = event(&mut from, |e| e["messages"].is_array()).await;
            assert!(message(&missed, "state").is_none(), "whole again: {missed}");
            if missed["messages"]
                .as_array()
                .unwrap()
                .iter()
                .any(is_waiting)
            {
                break;
            }
        }
    }
}

// ── `switchboard phone preview` (src/phone/preview.rs) ──

/// Behind the `net` feature, as the preview is.
#[cfg(feature = "net")]
mod preview_server {
    use super::*;

    /// A preview serving `dir`, in a runtime of its own; where it listens.
    fn preview(dir: &std::path::Path) -> std::net::SocketAddr {
        let (tx, rx) = std::sync::mpsc::channel();
        let dir = dir.to_path_buf();
        std::thread::spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .unwrap();
            runtime.block_on(async {
                let listener = switchboard::phone::preview::bind(Some(0)).await.unwrap();
                tx.send(listener.local_addr().unwrap()).unwrap();
                let _ = switchboard::phone::preview::serve(listener, dir).await;
            });
        });
        rx.recv().unwrap()
    }

    /// A request to the preview: its status and body.
    fn http(
        at: std::net::SocketAddr,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (u16, String) {
        http_with(at, method, path, body, "")
    }

    /// `http` with `headers`, each line ending in `\r\n`, sent too.
    fn http_with(
        at: std::net::SocketAddr,
        method: &str,
        path: &str,
        body: Option<Value>,
        headers: &str,
    ) -> (u16, String) {
        use std::io::Read;
        let mut stream = std::net::TcpStream::connect(at).unwrap();
        let body = body.map(|b| b.to_string()).unwrap_or_default();
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: {at}\r\n{headers}Connection: close\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
        let mut out = String::new();
        stream.read_to_string(&mut out).unwrap();
        let status = out[9..12].parse().unwrap();
        let body = out
            .split_once("\r\n\r\n")
            .map_or("", |(_, b)| b)
            .to_string();
        (status, body)
    }

    fn json_of(at: std::net::SocketAddr, path: &str) -> Value {
        let (status, body) = http(at, "GET", path, None);
        assert_eq!(status, 200, "{path}: {body}");
        serde_json::from_str(&body).unwrap()
    }

    /// An app's stream on the preview, following `panes`' conversations.
    struct App {
        at: std::net::SocketAddr,
        lines: std::io::BufReader<std::net::TcpStream>,
        stream: String,
        asked: u64,
    }

    impl App {
        fn open(at: std::net::SocketAddr, panes: &[u32]) -> (App, Value) {
            use base64::Engine;
            let kinds = [
                "tabs", "panes", "prompts", "prs", "tickets", "notes", "views", "actions",
            ];
            let mut parts: Vec<Value> = kinds.iter().map(|k| json!({"type": k})).collect();
            parts.extend(
                panes
                    .iter()
                    .map(|p| json!({"type": "conversation", "pane": p})),
            );
            let hello = json!({"parts": parts, "last": null}).to_string();
            let hello = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(hello);
            let mut stream = std::net::TcpStream::connect(at).unwrap();
            let wait = common::deadline(Duration::from_secs(5)) - Instant::now();
            stream.set_read_timeout(Some(wait)).unwrap();
            write!(
                stream,
                "GET /api/connect?hello={hello} HTTP/1.1\r\nHost: {at}\r\nAccept: text/event-stream\r\n\r\n"
            )
            .unwrap();
            let mut app = App {
                at,
                lines: std::io::BufReader::new(stream),
                stream: String::new(),
                asked: 0,
            };
            let opened = app.next(|event| event["stream"].is_string());
            app.stream = opened["stream"].as_str().unwrap().to_string();
            let first = app.next(|event| event["messages"].is_array());
            (app, first)
        }

        /// The next event `is_it` takes.
        fn next(&mut self, is_it: impl Fn(&Value) -> bool) -> Value {
            use std::io::BufRead;
            loop {
                let mut line = String::new();
                self.lines.read_line(&mut line).expect("an event in time");
                let Some(data) = line.strip_prefix("data:") else {
                    continue;
                };
                let event: Value = serde_json::from_str(data.trim()).unwrap();
                if is_it(&event) {
                    return event;
                }
            }
        }

        /// A message said on it, and what answers it: a reply or an outcome.
        fn say(&mut self, mut message: Value) -> Value {
            self.asked += 1;
            message["request"] = json!(self.asked);
            let body = json!({"stream": self.stream, "message": message});
            let (status, told) = http(self.at, "POST", "/api/say", Some(body));
            assert_eq!(status, 200, "{told}");
            let asked = json!(self.asked);
            let answers = |event: &Value| -> Option<Value> {
                let mut all = event["messages"].as_array()?.iter();
                let found = all.find(|m| m["request"] == asked)?;
                Some(
                    found["reply"]
                        .as_object()
                        .or(found["outcome"].as_object())?
                        .clone()
                        .into(),
                )
            };
            answers(&self.next(|event| answers(event).is_some())).unwrap()
        }

        fn run(&mut self, action: &str, on: Value, given: Value) -> Value {
            self.say(json!({"type": "run", "action": action, "on": on, "given": given}))
        }

        fn ask(&mut self, wanted: Value) -> Value {
            self.say(json!({"type": "ask", "wanted": wanted}))
        }
    }

    /// The things of a part, whole, as an app that opens now is sent them.
    fn held(at: std::net::SocketAddr, part: &str) -> Vec<Value> {
        let (_, first) = App::open(at, &[]);
        whole(&first, part)[part].as_array().unwrap().clone()
    }

    /// A part whole in a stream's first event.
    fn whole(first: &Value, part: &str) -> Value {
        let messages = first["messages"].as_array().unwrap();
        let parts = messages.iter().filter_map(|m| m["parts"].as_array());
        let mut wholes = parts.flatten().filter(|p| p["type"] == part);
        wholes
            .next()
            .unwrap_or_else(|| panic!("no {part}: {first}"))
            .clone()
    }

    fn with_id(things: &[Value], id: u32) -> Value {
        things.iter().find(|t| t["id"] == id).unwrap().clone()
    }

    fn asks(messages: &Value) -> Vec<String> {
        let all = messages.as_array().unwrap().iter();
        all.filter(|m| m["who"]["type"] == "you")
            .map(|m| m["text"].as_str().unwrap().to_string())
            .collect()
    }

    fn assets() -> std::path::PathBuf {
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/phone")
    }

    #[test]
    fn the_preview_serves_the_app_and_made_up_tabs_on_loopback_alone() {
        let at = preview(&assets());
        assert_eq!(at.ip(), std::net::Ipv4Addr::LOCALHOST);
        let (status, page) = http(at, "GET", "/", None);
        assert_eq!(status, 200);
        assert!(page.contains("/app.js"), "{page}");
        let (_, css) = http(at, "GET", "/app.css", None);
        assert!(css.contains("var(--safe-area-inset-top, 0px)"));
        assert!(!css.contains("env(safe-area-inset"));
        let (_, frame) = http(at, "GET", "/preview", None);
        assert!(frame.contains("<iframe"), "{frame}");
        assert_eq!(http(at, "GET", "/sw.js", None).0, 404, "no service worker");
        // A page whose name was pointed at 127.0.0.1 is refused.
        let mut stream = std::net::TcpStream::connect(at).unwrap();
        write!(
            stream,
            "GET /api/me HTTP/1.1\r\nHost: rebound.example:{}\r\nConnection: close\r\n\r\n",
            at.port()
        )
        .unwrap();
        let mut refused = String::new();
        std::io::Read::read_to_string(&mut stream, &mut refused).unwrap();
        assert!(refused.starts_with("HTTP/1.1 403"), "{refused}");
        assert_eq!(json_of(at, "/api/me")["paired"], true);
        let (_, first) = App::open(at, &[13]);
        assert_eq!(whole(&first, "tabs")["tabs"].as_array().unwrap().len(), 23);
        let conversation = whole(&first, "conversation")["conversation"].clone();
        assert!(!conversation["messages"].as_array().unwrap().is_empty());
    }

    /// A long made-up conversation's channel opens on its last 20 turns,
    /// and asking for the ones before answers them, back to its start.
    #[test]
    fn the_preview_answers_a_long_channels_turns_before() {
        let at = preview(&assets());
        let (mut app, first) = App::open(at, &[31]);
        let last = whole(&first, "conversation")["conversation"].clone();
        let said = asks(&last["messages"]);
        assert_eq!(said.len(), 20, "{last}");
        assert!(said[19].starts_with("Step 64:"), "{last}");
        assert_eq!(last["earlier"], true);
        let mut from = last["from"].as_u64().unwrap();
        let mut before = |from: u64| {
            let earlier = app.ask(json!({"type": "earlier", "pane": 31, "before": from}));
            let messages = earlier["messages"].as_array().unwrap();
            assert!(messages.iter().all(|m| m["place"].as_u64().unwrap() < from));
            earlier
        };
        let mut earlier = before(from);
        let said = asks(&earlier["messages"]);
        assert_eq!(said.len(), 20);
        assert!(said[0].starts_with("Step 25:"), "{earlier}");
        assert!(said[19].starts_with("Step 44:"), "{earlier}");
        from = earlier["from"].as_u64().unwrap();
        while earlier["earlier"] == true {
            earlier = before(from);
            from = earlier["from"].as_u64().unwrap();
        }
        assert_eq!(from, 0);
        let first = &asks(&earlier["messages"])[0];
        assert!(first.starts_with("Step 1:"), "{earlier}");
    }

    /// The made-up tabs carry what of their PR, ticket and note they have,
    /// and the preview answers each from made-up data (boards 189 and 190).
    #[test]
    fn the_preview_answers_a_made_up_tabs_pr_ticket_and_note() {
        let at = preview(&assets());
        let (mut app, first) = App::open(at, &[]);
        let tabs = whole(&first, "tabs")["tabs"].as_array().unwrap().clone();
        let has = |pane: u32| {
            let tab = with_id(&tabs, pane);
            ["pr", "ticket", "note"].map(|kind| tab[kind].is_string())
        };
        assert_eq!(has(11), [true, true, true]);
        assert_eq!(has(13), [true, false, false]);
        assert_eq!(has(14), [false, false, true]);
        let mut read = |pane: u32, kind: &str| {
            let id = with_id(&tabs, pane)[kind].clone();
            app.ask(json!({"type": kind, kind: id}))[kind].clone()
        };
        let pr = read(11, "pr");
        assert!(pr["pr"]["id"].as_str().unwrap().ends_with("#142"), "{pr}");
        assert_eq!(read(11, "ticket")["ticket"]["id"], "ABC-142");
        let note = read(14, "note");
        assert_eq!(note["note"]["title"], "Plan - Orders Migration");
    }

    /// A picture comes by a request of its own, never on the stream.
    #[test]
    fn the_preview_hands_out_its_pictures_by_their_ids() {
        let at = preview(&assets());
        let (_app, first) = App::open(at, &[11, 12, 13, 14, 15, 16, 31]);
        let mut ids = Vec::new();
        for part in first["messages"].as_array().unwrap() {
            for held in part["parts"].as_array().into_iter().flatten() {
                let said = held["conversation"]["messages"].as_array();
                let pictures = said.into_iter().flatten();
                let pictures = pictures.flat_map(|m| m["pictures"].as_array().unwrap().clone());
                ids.extend(pictures.map(|p| p["id"].as_str().unwrap().to_string()));
            }
        }
        assert!(!ids.is_empty(), "a made-up tab shows one: {first}");
        let (status, body) = http(at, "GET", &format!("/api/pictures/{}", ids[0]), None);
        assert_eq!(status, 200, "{body}");
        assert!(body.contains("<svg"), "{body}");
        let (status, _) = http(at, "GET", "/api/pictures/none.png", None);
        assert_eq!(status, 404);
    }

    /// The preview stamps app.js with its own build, as the phone server
    /// stamps app.js and sw.js.
    #[test]
    fn the_preview_stamps_the_app_with_its_builds_commit() {
        let at = preview(&assets());
        let (status, app) = http(at, "GET", "/app.js", None);
        assert_eq!(status, 200);
        let stamp = format!("const BUILD = \"{}", env!("SWITCHBOARD_COMMIT"));
        assert!(app.contains(&stamp), "{}", &app[..app.len().min(600)]);
        assert!(!app.contains("const BUILD = \"dev\";"));
        // The build the drawer tells a page behind by is the same one.
        let me = json_of(at, "/api/me");
        assert!(
            stamp.ends_with(me["build"].as_str().unwrap().split('+').next().unwrap()),
            "{me}"
        );
    }

    /// The frame's tap with a new build waiting has the app told of a newer
    /// build (and stamped with it), and what a tapped push led to, as the
    /// page reports it, is kept for the frame to say.
    #[test]
    fn the_preview_waits_a_new_build_and_keeps_what_a_tap_led_to() {
        let at = preview(&assets());
        let before = json_of(at, "/api/me")["build"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(http(at, "POST", "/preview/newer", None).0, 200);
        let newer = format!("{before}+new1");
        assert_eq!(json_of(at, "/api/me")["build"], newer.as_str());
        let (_, app) = http(at, "GET", "/app.js", None);
        assert!(app.contains(&format!("const BUILD = \"{newer}\";")));
        // Again, a newer one still.
        assert_eq!(http(at, "POST", "/preview/newer", None).0, 200);
        assert_eq!(json_of(at, "/api/me")["build"], format!("{before}+new2"));

        assert_eq!(json_of(at, "/preview/taps")["taps"], json!([]));
        let (status, _) = http_with(
            at,
            "GET",
            "/api/me",
            None,
            "X-Switchboard-Tap: tab=7&kept=no&worker=none&did=opened\r\n",
        );
        assert_eq!(status, 200);
        assert_eq!(
            json_of(at, "/preview/taps")["taps"],
            json!([
                "preview tapped a push for tab 7: the page opened the tab; its service worker (none) kept nothing"
            ])
        );
    }

    /// Stop on the made-up working tab leaves it idle, and is refused on a
    /// tab that isn't working, as the server refuses it.
    #[test]
    fn stop_idles_the_made_up_working_tab_and_refuses_an_idle_one() {
        let at = preview(&assets());
        let state = || with_id(&held(at, "tabs"), 16)["claude"].clone();
        let (mut app, _) = App::open(at, &[]);
        let mut stop = || app.run("stop", json!({"type": "pane", "pane": 16}), json!({}));
        assert_eq!(state(), "working");
        assert_eq!(stop()["type"], "done");
        assert_eq!(state(), "idle");
        let again = stop();
        assert_eq!(again["type"], "refused", "{again}");
        assert!(again["why"].as_str().unwrap().contains("isn't working"));
    }

    #[test]
    fn a_route_that_takes_no_body_waits_for_one_still_on_its_way() {
        use std::io::Read;
        let at = preview(&assets());
        let mut stream = std::net::TcpStream::connect(at).unwrap();
        write!(
            stream,
            "POST /preview/reply HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\nContent-Type: application/json\r\nContent-Length: 2\r\n\r\n"
        )
        .unwrap();
        let moment = || {
            std::thread::sleep(common::deadline(Duration::from_millis(100)) - Instant::now());
        };
        moment();
        stream.write_all(b"{}").unwrap();
        // Read once a reset has had time to arrive, which loses an answer
        // not read yet.
        moment();
        let mut out = String::new();
        stream.read_to_string(&mut out).unwrap();
        assert!(out.starts_with("HTTP/1.1 200"), "{out}");
    }

    #[test]
    fn an_answer_clears_the_made_up_question_and_offline_holds_until_back() {
        let at = preview(&assets());
        let state = || with_id(&held(at, "tabs"), 11)["claude"].clone();
        assert_eq!(state(), "waiting");
        let prompt = with_id(&held(at, "panes"), 11)["prompt"].clone();
        let (mut app, _) = App::open(at, &[]);
        let mut yes = || {
            let on = json!({"type": "prompt", "prompt": prompt});
            app.run("answer", on, json!({"choice": ["1"]}))
        };
        let told = yes();
        assert_eq!(told["type"], "done", "{told}");
        assert_eq!(with_id(&held(at, "panes"), 11)["prompt"], Value::Null);
        assert_eq!(state(), "working");
        let (_, first) = App::open(at, &[11]);
        let conversation = whole(&first, "conversation")["conversation"].clone();
        assert_eq!(asks(&conversation["messages"]).last().unwrap(), "Yes");
        // The question gone, the same answer is refused.
        assert_eq!(yes()["type"], "refused");

        assert_eq!(http(at, "POST", "/preview/offline", None).0, 200);
        app.next(|event| event["live"] == false);
        let message = json!({"type": "run", "request": 99, "action": "message", "on": {"type": "pane", "pane": 16}, "given": {"words": ["hello"]}});
        let body = json!({"stream": app.stream, "message": message});
        assert_eq!(http(at, "POST", "/api/say", Some(body)).0, 503);
        assert_eq!(http(at, "POST", "/preview/online", None).0, 200);
        assert_eq!(held(at, "tabs").len(), 23);
    }

    #[test]
    fn a_reminder_is_set_refused_and_cleared_on_the_made_up_tabs() {
        let at = preview(&assets());
        let (mut app, first) = App::open(at, &[]);
        let tab = whole(&first, "tabs")["tabs"][0]["id"].as_u64().unwrap() as u32;
        let on = json!({"type": "tab", "tab": tab});
        let offers = app.ask(json!({"type": "offers", "on": on}))["offers"].clone();
        let mut offers = offers.as_array().unwrap().iter();
        let remind = offers.find(|o| o["action"] == "remind").unwrap();
        let times = remind["choices"]["when"].as_array().unwrap();
        assert_eq!(times.len(), 5);
        let refused = app.run("remind", on.clone(), json!({"when": ["soonish"]}));
        assert_eq!(refused["type"], "refused");
        let why = refused["why"].as_str().unwrap();
        assert!(why.contains("isn't a time I know"), "{why}");
        let given = json!({"when": ["45m"], "words": ["check the deploy"]});
        assert_eq!(app.run("remind", on.clone(), given)["type"], "done");
        let set = with_id(&held(at, "tabs"), tab)["reminder"].clone();
        assert_eq!(set["note"], "check the deploy", "{set}");
        assert_eq!(set["due"], false, "{set}");
        assert_eq!(app.run("clear-reminder", on, json!({}))["type"], "done");
        assert!(with_id(&held(at, "tabs"), tab)["reminder"].is_null());
    }

    #[test]
    fn a_saved_file_sends_a_reload() {
        use std::io::{BufRead, BufReader};
        let dir = common::TempDir::new("sb-phone-preview");
        for entry in std::fs::read_dir(assets()).unwrap() {
            let entry = entry.unwrap();
            std::fs::copy(entry.path(), dir.path().join(entry.file_name())).unwrap();
        }
        let at = preview(dir.path());
        let mut stream = std::net::TcpStream::connect(at).unwrap();
        write!(
            stream,
            "GET /preview/reload HTTP/1.1\r\nHost: {at}\r\nAccept: text/event-stream\r\n\r\n"
        )
        .unwrap();
        let mut reader = BufReader::new(stream.try_clone().unwrap());
        let mut line = String::new();
        // The headers read, the stream is open before the file is saved.
        loop {
            line.clear();
            reader.read_line(&mut line).unwrap();
            if line == "\r\n" {
                break;
            }
        }
        let css = dir.path().join("app.css");
        let mut text = std::fs::read_to_string(&css).unwrap();
        text.push_str("\n.saved { color: red; }\n");
        std::fs::write(&css, text).unwrap();
        stream
            .set_read_timeout(Some(
                common::deadline(Duration::from_secs(5)).saturating_duration_since(Instant::now()),
            ))
            .unwrap();
        loop {
            line.clear();
            reader
                .read_line(&mut line)
                .expect("a reload before the deadline");
            if line.starts_with("data:") {
                assert_eq!(line.trim(), "data: app.css");
                break;
            }
        }
    }
}

/// The Claude pane's conversation given a transcript, as Claude Code
/// writes one, and followed until its first message comes.
fn with_transcript(server: &TestServer, pane: &str) -> Phone {
    let dir = server.home.join(".claude/projects/phone");
    std::fs::create_dir_all(&dir).unwrap();
    let line = json!({"type": "user", "message": {"content": "show me"}});
    std::fs::write(dir.join("s-phone.jsonl"), format!("{line}\n")).unwrap();
    let mut phone = Phone::connect(server);
    phone.follow(pane);
    phone.until("its transcript", |h| {
        h["conversation"]["messages"][0]["text"] == "show me"
    });
    phone
}

/// The messages of the followed conversation that show pictures.
fn looks(held: &Value) -> Vec<Value> {
    let all = held["conversation"]["messages"].as_array().unwrap().clone();
    let shows = |m: &Value| m["who"]["type"] == "showed";
    all.into_iter().filter(shows).collect()
}

/// Waits a moment for what would come of a `look` that should add nothing.
fn grace() {
    std::thread::sleep(Duration::from_millis(1500) * common::patience());
}

/// `look` in a Claude tab (src/remote/looks.rs): its pictures copied into
/// the images folder and in its conversation as the phone follows it, each
/// read by its name, a before and after titled so, and a video adding none.
#[test]
fn a_look_in_a_claude_tab_reaches_its_channel_on_the_phone() {
    let server = TestServer::start_with_settings(r#"{"phone": true}"#);
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = claude_pane(&server);
    let mut phone = with_transcript(&server, &pane);
    let picture = |name: &str, size: u32| {
        let file = server.dir.path().join(name);
        common::four_colours(&file, size);
        file.to_string_lossy().into_owned()
    };
    let (a, b) = (picture("a.png", 64), picture("b.png", 32));
    server.ok(&["look", "-t", &pane, &a, &b]);
    let looked = phone.until("the look", |h| looks(h).len() == 1);
    let look = &looks(&looked)[0];
    let images = server.state.join("phone/images");
    let shown = look["pictures"].as_array().unwrap();
    let of = |key: &str| -> Vec<String> {
        let all = shown.iter().map(|p| p[key].as_str().unwrap().to_string());
        all.collect()
    };
    let names = of("id");
    assert_eq!(names.len(), 2, "{look}");
    assert_eq!(of("title"), ["tab-1 a.png", "tab-1 b.png"]);
    let read = phone.ask(json!({"type": "picture", "picture": names[0]}));
    assert_eq!(read["media"], "image/png", "{read}");
    for name in &names {
        assert!(images.join(name).is_file(), "{name} copied");
    }

    server.ok(&["look", "-t", &pane, "--before-after", &a, &b]);
    let both = phone.until("the before and after", |h| looks(h).len() == 2);
    let look = &looks(&both)[1];
    assert_eq!(look["pictures"][0]["title"], "tab-1 Before", "{look}");
    assert_eq!(look["pictures"][1]["title"], "tab-1 After", "{look}");

    let video = server.dir.path().join("demo.mp4");
    std::fs::write(&video, b"\0\0\0\x18ftypmp42").unwrap();
    server.ok(&["look", "-t", &pane, video.to_str().unwrap()]);
    // Nor do pictures you asked a tool (the diff) to show.
    server.ok(&["look", "-t", &pane, "--over", "--before-after", &a, &b]);
    grace();
    server.ok(&["set", "-t", &pane, "@agent_state", "waiting"]);
    let after = phone.until("it waiting", |h| h["tabs"][0]["claude"] == "waiting");
    assert_eq!(looks(&after).len(), 2);
}

/// With Settings' `phone_look_pictures` off, a `look`'s
/// pictures are kept, for the frontends on the computer, and the phone is
/// sent none.
#[test]
fn a_look_with_the_setting_off_reaches_nothing_on_the_phone() {
    let server =
        TestServer::start_with_settings(r#"{"phone": true, "phone_look_pictures": false}"#);
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = claude_pane(&server);
    let mut phone = with_transcript(&server, &pane);
    let file = server.dir.path().join("a.png");
    common::four_colours(&file, 64);
    server.ok(&["look", "-t", &pane, file.to_str().unwrap()]);
    grace();
    server.ok(&["set", "-t", &pane, "@agent_state", "waiting"]);
    let after = phone.until("it waiting", |h| h["tabs"][0]["claude"] == "waiting");
    assert!(looks(&after).is_empty(), "{after}");
    assert!(server.state.join("phone/images").exists());
}

/// A look's message in the channel (assets/phone/app.js's `message`): its
/// thumbnails under their titles, still in sight with the turn's steps
/// folded, and a tap on one showing it whole; skipped without Node.
#[test]
fn a_looks_pictures_show_in_the_channel_and_whole_on_a_tap() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
vm.runInContext(`
  state.me = { paired: true, computer: "mac" };
  listen();
  state.open = "5";
`, ctx);
tell([{ pane: "%5", index: 2, name: "phone", state: "done", turn: { prompt: "go" } }]);
const messages = [
  { who: "you", text: "Show me", at: 1 },
  { who: "tool", text: "Bash: switchboard look --before-after a.png b.png", at: 2 },
  { who: "look", text: "Showed a before and after", images: ["a.png", "b.png"], titles: ["tab-3 Before", "tab-3 After"], at: 3 },
  { who: "tool", text: "Bash: cargo test", at: 4 },
  { who: "claude", text: "Here they are.", at: 5 },
];
vm.runInContext("state.messages = " + JSON.stringify(messages) + "; render(true);", ctx);
const shots = app.querySelectorAll("button.shot");
console.log("shots=" + shots.length);
console.log("from=" + app.querySelectorAll("img").map((i) => i.src).join(","));
console.log("titles=" + app.querySelectorAll("figcaption").map((c) => c.textContent).join(","));
shots[1].click();
console.log("whole=" + vm.runInContext("state.full", ctx));
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "shots=2",
            "from=/api/pictures/a.png,/api/pictures/b.png",
            "titles=tab-3 Before,tab-3 After",
            "whole=b.png",
        ],
        "{stdout}"
    );
}

/// assets/phone/app.js's `buzz`, in Node over a stand-in for the page:
/// `navigator.vibrate` where the browser has it, else a click on a hidden
/// switch's label made for each buzz and removed after it. Skipped without
/// Node.
#[test]
fn buzz_vibrates_or_clicks_the_hidden_switch() {
    let script = r#"
const vm = require("vm");
const fs = require("fs");
const added = [];
class Node {
  constructor() { this.kids = []; }
  append(...k) { for (const kid of k) kid.parent = this; this.kids.push(...k); if (this === body) added.push(...k); }
}
class Element extends Node {
  constructor(tag) { super(); this.tag = tag; this.attrs = {}; this.style = {}; this.clicks = 0; this.clickedIn = false; }
  setAttribute(k, v) { this.attrs[k] = v; }
  addEventListener() {}
  click() { this.clicks++; this.clickedIn = this.parent === body; }
  remove() { const kids = this.parent.kids; kids.splice(kids.indexOf(this), 1); this.parent = null; }
}
const body = new Element("body");
const vibrated = [];
const navigator = {};
const ctx = vm.createContext({
  Node,
  navigator,
  document: {
    body,
    getElementById: () => null,
    addEventListener: () => {},
    createElement: (tag) => new Element(tag),
    createTextNode: (t) => Object.assign(new Node(), { text: t }),
  },
  setTimeout: () => {},
  window: { addEventListener: () => {} },
  history: { replaceState: () => {} },
  location: { hash: "" },
  fetch: () => new Promise(() => {}),
  console,
});
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
const run = (code) => vm.runInContext(code, ctx);
// What was vibrated, what stays in the page, and each label added: clicked
// once while in the page, hidden, holding a switch Tab never reaches.
const show = (l) => [l.tag, l.clicks, l.clickedIn, l.style.display, "style" in l.attrs, l.attrs["aria-hidden"], l.kids[0].attrs.type, "switch" in l.kids[0].attrs, l.kids[0].attrs.tabindex].join(":");
const seen = () => console.log(vibrated.join(",") + " " + body.kids.length + " " + (added.length ? added.map(show).join(" ") : "-"));

navigator.vibrate = (ms) => vibrated.push(ms);
run("buzz()");
seen();
delete navigator.vibrate;
run("buzz(); buzz()");
seen();
// Answering: a tick of a question that takes several answers buzzes nothing, its Submit does.
navigator.vibrate = (ms) => vibrated.push(ms);
run(`state.open = "4";
  state.tabs = [{ index: 4, pane: "%4", name: "t", state: "waiting", prompt: { id: "q", multi: true, options: [{ n: 1 }, { n: 2 }] } }];`);
vibrated.length = 0;
run(`answer("1"); state.sent = null; answer("submit")`);
console.log("answered=" + vibrated.length);
"#;
    let Some(out) = run_app_js(script) else {
        return;
    };
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(
        lines,
        [
            "10 0 -",
            "10 0 label:1:true:none:false:true:checkbox:true:-1 label:1:true:none:false:true:checkbox:true:-1",
            "answered=1",
        ],
        "{out}"
    );
}

/// Mission control's panel (assets/phone/app.js, boards 185 to 187), run in
/// Node over a page made of plain objects: a channel's ⋯ leads with
/// Mission control, which opens the panel on its views with what needs you
/// counted; a view's items show under its groups, an item's menu lists
/// what the computer sent, an option that asks does so with No at the left
/// and Yes lit at the right before it posts, Go to tab opens that tab's
/// channel, and a menu whose options changed is closed; skipped without
/// Node.
#[test]
fn the_mission_control_panel_lists_views_and_runs_their_options() {
    let script = [PRELUDE, COMPUTER].concat()
        + r##"vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
const take = { label: "Take it out of the merge queue", action: "leave-merge-queue", asks: true };
const queue = (offers) => tell(
  [{ index: 2, pane: "%12", name: "stable note IDs", state: "idle", words: "idle" }],
  { screen: true, views: [
    { key: "landing", title: "Landing", line: "1 in the queue", groups: [
      { title: "In the queue", items: [
        { id: "q93", title: "#93 stable note IDs", detail: "tab 2 · next train", state: "landing", offers },
      ] },
    ] },
    { key: "ci", title: "CI", line: "1 failing", needs: 1, state: "failed" },
  ] },
);
const go = { label: "Go to tab 2", action: "go-to-tab", given: { tab: "12" } };
queue([go, take]);
vm.runInContext('openTab("12")', ctx);
computer.answer = (m) => {
  if (m.type === "ask") return { type: "offers", offers: [] };
  const question = { id: 7, words: "Take #93 out of the merge queue?" };
  return m.action === "leave-merge-queue" ? { type: "asks", question } : done("Taken out.");
};
const tick = () => new Promise((r) => setImmediate(r));
const text = (n) => n.text;
const options = () => body.all((x) => x.attrs.role === "menuitem").map(text);
const button = (label) => body.all((x) => x.tag === "button" && x.text === label)[0];
const out = [];
(async () => {
  app.all((x) => x.attrs["aria-label"] === "Tab 2's menu")[0].fire("click");
  out.push("menu=" + options().join(","));
  button("Mission control›").fire("click");
  const rows = () => body.all((x) => x.attrs["data-view"]).map((r) => r.attrs["data-view"] + ":" + r.text);
  out.push("views=" + rows().join("|"));
  body.all((x) => x.attrs["data-view"] === "landing")[0].fire("click");
  out.push("items=" + body.all((x) => x.attrs["data-item"]).map(text).join("|"));
  body.all((x) => x.attrs["data-item"] === "q93")[0].fire("click");
  out.push("options=" + options().join(","));
  button("Take it out of the merge queue…").fire("click");
  await tick();
  const answers = body.all((x) => x.className === "answers")[0].kids.map((k) => k.text + (k.className.includes("lit") ? "*" : ""));
  out.push("asks=" + body.text.includes("Take #93 out of the merge queue? [Y/n]") + " answers=" + answers.join(",") + " ran=" + computer.ran().join(","));
  button("Yes").fire("click");
  await tick();
  out.push("yes=" + computer.ran().pop());
  // No, or closing the box, is told too, so the computer keeps no question open.
  body.all((x) => x.attrs["data-item"] === "q93")[0].fire("click");
  button("Take it out of the merge queue…").fire("click");
  await tick();
  button("No").fire("click");
  await tick();
  out.push("no=" + computer.ran().pop());
  // A menu whose options the computer changed is closed.
  body.all((x) => x.attrs["data-item"] === "q93")[0].fire("click");
  queue([go]);
  out.push("stale=" + vm.runInContext("state.menu", ctx));
  body.all((x) => x.attrs["data-item"] === "q93")[0].fire("click");
  button("Go to tab 2").fire("click");
  out.push("go=" + vm.runInContext("state.open + ' ' + state.panel", ctx));
  console.log(out.join("\n"));
})();
"##;
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "menu=Mission control›,Pin it,Remind me,New tab,Show the screen,Close tab",
            "views=landing:○Landing1 in the queue|ci:✕CI11 failing",
            "items=▲#93 stable note IDstab 2 · next train",
            "options=Go to tab 2,Take it out of the merge queue…",
            r#"asks=true answers=No,Yes* ran=leave-merge-queue item landing q93 {}"#,
            "yes=answer to 7 yes",
            "no=answer to 7 no",
            "stale=null",
            "go=12 null",
        ],
        "{stdout}"
    );
}

/// A view tapped in mission control's panel (assets/phone/app.js) opens
/// full screen over it, with no strip beside it and ‹ at its header's left,
/// as a step in the page's history; ‹ goes back through the phone's own
/// back, and the panel shows again on its list, still open; skipped without
/// Node.
#[test]
fn a_view_opens_full_screen_and_back_returns_to_the_panels_list() {
    let script = [PRELUDE, COMPUTER].concat()
        + r##"const pushed = [];
let popstate = null;
let backs = 0;
ctx.history = {
  state: null,
  replaceState() {},
  pushState(s) { pushed.push(s); ctx.history.state = s; },
  back() { backs++; ctx.history.state = null; popstate(); },
};
ctx.window.addEventListener = (name, f) => { if (name === "popstate") popstate = f; };
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
tell(
  [{ index: 2, pane: "%12", name: "stable note IDs", state: "idle", words: "idle" }],
  { without: ["read-again"], views: [
    { key: "landing", title: "Landing", line: "1 in the queue", groups: [
      { title: "In the queue", items: [
        { id: "q93", title: "#93 stable note IDs", detail: "tab 2 · next train", state: "landing",
          offers: [{ label: "Go to tab 2", action: "go-to-tab", given: { tab: "12" } }] },
      ] },
    ] },
  ] },
);
vm.runInContext("openTab('12'); edgeSwipe();", ctx);
const button = (label) => body.all((x) => x.tag === "button" && x.text === label)[0];
const of = (cls) => body.all((x) => x.className.split(" ").includes(cls));
const out = [];
app.all((x) => x.attrs["aria-label"] === "Tab 2's menu")[0].fire("click");
button("Mission control›").fire("click");
timers.splice(0).forEach((f) => f && f());
body.all((x) => x.attrs["data-view"] === "landing")[0].fire("click");
const screen = of("panel-view")[0];
const head = screen.kids[0];
out.push("screen=" + screen.parent.className + " strip=" + screen.all((x) => x.className === "panel-strip").length + " head=" + head.kids.map((k) => k.text).join("|"));
out.push("items=" + screen.all((x) => x.attrs["data-item"]).length + " panel=" + of("panel")[0].all((x) => x.attrs["data-item"]).length + " pushed=" + JSON.stringify(pushed));
head.all((x) => x.attrs["aria-label"] === "Back to the views")[0].fire("click");
timers.splice(0).forEach((f) => f && f());
out.push("back=" + backs + " view=" + vm.runInContext("state.panel.view", ctx) + " screens=" + of("panel-view").length + " layers=" + of("panel-layer").length);
out.push("list=" + body.all((x) => x.attrs["data-view"]).map((r) => r.attrs["data-view"]).join("|"));
// Going to a tab from an open view takes its history step back first.
body.all((x) => x.attrs["data-view"] === "landing")[0].fire("click");
body.all((x) => x.attrs["data-item"] === "q93")[0].fire("click");
button("Go to tab 2").fire("click");
out.push("go=" + backs + " " + ctx.history.state + " " + vm.runInContext("state.open + ' ' + state.panel", ctx));
// A tab opened under an open view, as a tapped push opens one, closes it first.
app.all((x) => x.attrs["aria-label"] === "Tab 2's menu")[0].fire("click");
button("Mission control›").fire("click");
body.all((x) => x.attrs["data-view"] === "landing")[0].fire("click");
vm.runInContext("openTab('12')", ctx);
out.push("pushed=" + backs + " " + ctx.history.state + " " + vm.runInContext("state.panel", ctx));
console.log(out.join("\n"));
"##;
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "screen=panel-layer strip=0 head=‹|Landing",
            r#"items=1 panel=0 pushed=[{"view":"landing"}]"#,
            "back=1 view=null screens=0 layers=1",
            "list=landing",
            "go=2 null 12 null",
            "pushed=3 null null",
        ],
        "{stdout}"
    );
}

/// A mission control view as the phone holds it.
fn view(held: &Value, id: &str) -> Value {
    let views = held["views"].as_array().into_iter().flatten();
    let found = views.clone().find(|v| v["id"] == id);
    found.cloned().unwrap_or(Value::Null)
}

/// Mission control's views as the phone is sent them: the Notifications
/// view's items, each with the options of its mission control menu the
/// phone keeps, while Settings' `phone_views` is on, and no views with it
/// off; a kept option runs, and one the phone leaves out or never offered
/// is refused.
#[test]
fn the_phone_is_sent_mission_controls_views_and_runs_their_options() {
    let server = started();
    server.ok(&["new-tab", "-d", "-n", "plain"]);
    let tab = server.list()["sessions"][0]["tabs"][1]["id"]
        .as_str()
        .unwrap()
        .to_string();
    server.ok(&["ready", "-t", &tab, "Diff"]);
    let mut phone = Phone::connect(&server);
    let notice = |held: &Value| -> Option<Value> {
        let groups = view(held, "notifications")["groups"].as_array()?.clone();
        let mut items = groups.iter().flat_map(|g| g["items"].as_array().unwrap());
        let has_options = |i: &&Value| !i["offers"].as_array().unwrap().is_empty();
        items.find(has_options).cloned()
    };
    let held = phone.until("the notification", |h| notice(h).is_some());
    let item = notice(&held).unwrap();
    let offers = item["offers"].as_array().unwrap();
    let offered: Vec<&str> = offers
        .iter()
        .map(|o| o["action"].as_str().unwrap())
        .collect();
    assert!(offered.contains(&"dismiss"), "{item}");
    // Going to a tab running no Claude has no channel on the phone.
    assert!(!offered.contains(&"go-to-tab"), "{item}");

    // What mission control offers that the phone leaves out (its tab,
    // which has no channel), and what neither offers, are refused.
    let on = |id: &Value| json!({"type": "item", "view": "notifications", "item": id});
    let to = number(&tab).to_string();
    refused(phone.run("go-to-tab", on(&item["id"]), &[("tab", &to)]));
    refused(phone.run("dismiss", on(&json!("gone")), &[]));

    // A kept option runs, and the notification is gone from the view.
    said(phone.run("dismiss", on(&item["id"]), &[]));
    let id = item["id"].as_str().unwrap().to_string();
    phone.until("it gone", |h| {
        !view(h, "notifications").to_string().contains(&id)
    });

    // Off, no views, and a tap is refused.
    common::write_settings(&server.home, json!({ "phone": true, "phone_views": false }));
    let off = phone.until("no views", |h| h["views"] == json!([]));
    assert!(off["tabs"].is_array());
    let ci = json!({"type": "view", "view": "ci"});
    refused(phone.run("refresh", ci, &[]));
}

/// The Usage view as the phone is sent it: last in `Welcome`'s order while
/// Settings' `usage` is on, its line the fullest limit and today's spend, a
/// limit past 90% counted as needing you, nothing on it acting; gone with
/// `usage` off.
#[test]
fn the_phone_is_sent_usage_while_it_is_on() {
    let server = TestServer::start_with_settings(r#"{ "phone": true }"#);
    let usage = server.state.join("usage");
    std::fs::create_dir_all(&usage).unwrap();
    let now = switchboard::util::now_secs();
    std::fs::write(
        usage.join("limits"),
        json!({
            "five_hour": { "used_percentage": 92, "resets_at": now + 7_830 },
            "seven_day": { "used_percentage": 40, "resets_at": now + 3 * 86_400 },
        })
        .to_string(),
    )
    .unwrap();
    let mut phone = Phone::connect(&server);
    let last = phone.frontend.welcome.views.last().unwrap();
    assert_eq!(last.0, "usage", "after the rest");
    let held = phone.until("its limits", |h| {
        view(h, "usage")["holds"]["limits"][0].is_object()
    });
    let u = view(&held, "usage");
    assert_eq!(u["title"], "Usage");
    assert_eq!(u["line"], "5-hour 92% · $0.00 today", "{u}");
    assert_eq!(u["needs_you"], 1);
    assert_eq!(u["state"], "needs_you");
    let five = &u["holds"]["limits"][0];
    assert_eq!(five["used"], 92.0);
    assert_eq!(five["state"], "near");
    assert_eq!(five["resets_at"], (now + 7_830) * 1000);
    assert_eq!(u["offers"], json!([]));

    common::write_settings(&server.home, json!({ "phone": true, "usage": false }));
    phone.until("it gone", |h| view(h, "usage").is_null());
}

/// The Usage view in assets/phone/app.js: each limit a meter in its tone
/// with its percent, its reset and, paced over, where it ends up; today's
/// and the week's spend; today's top tabs, a tap on an open one opening its
/// channel and a closed one doing nothing; skipped without Node.
#[test]
fn the_usage_view_draws_its_limits_spend_and_tabs() {
    let script = [PRELUDE, COMPUTER].concat()
        + r##"vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
const limit = (key, name, used, inMinutes, pace, state) => ({ key, name, used, resets_at: Date.now() + inMinutes * 60000 + 30000, pace, state });
tell(
  [{ index: 2, pane: "%12", name: "stable note IDs", state: "idle", words: "idle" }],
  { views: [
    { key: "usage", title: "Usage", line: "5-hour 92% · $14.20 today", needs: 1, state: "needs_you", holds: {
      type: "usage", spent_today: 14.2, spent_this_week: 80.5,
      limits: [limit("five_hour", "5-hour", 91.8, 130, 130.2, "near"), limit("seven_day", "Week", 30, 45, null, "fine")],
      tabs: [{ tab: 12, number: 2, name: "stable note IDs", spent: 6 }, { tab: null, number: 9, name: "closed one", spent: 3 }],
    } },
  ] },
);
vm.runInContext("openTab('12')", ctx);
const button = (label) => body.all((x) => x.tag === "button" && x.text === label)[0];
const out = [];
app.all((x) => x.attrs["aria-label"] === "Tab 2's menu")[0].fire("click");
button("Mission control›").fire("click");
out.push("row=" + body.all((x) => x.attrs["data-view"])[0].text);
body.all((x) => x.attrs["data-view"] === "usage")[0].fire("click");
for (const l of body.all((x) => x.attrs["data-limit"])) {
  const fill = l.all((x) => (x.className || "").startsWith("fill"))[0];
  out.push(l.attrs["data-limit"] + "=" + l.text + " fill=" + fill.className + " " + fill.style.width);
}
out.push("spend=" + body.all((x) => x.className === "spend").map((s) => s.text).join("|"));
const tabs = body.all((x) => (x.className || "").includes("usage-tab"));
out.push("tabs=" + tabs.map((t) => t.tag + ":" + t.text).join("|"));
tabs[0].fire("click");
out.push("go=" + vm.runInContext("state.open + ' ' + state.panel", ctx));
console.log(out.join("\n"));
"##;
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "row=●Usage15-hour 92% · $14.20 today",
            "five_hour=5-hour92%resets in 2h 10m · at this pace, 130% by then fill=fill needs 92%",
            "seven_day=Week30%resets in 45m fill=fill passed 30%",
            "spend=Today$14.20|This week$80.50",
            "tabs=button:●2stable note IDs$6.00|div:○9closed one$3.00",
            "go=12 null",
        ],
        "{stdout}"
    );
}

/// A tab's PR, ticket and note as the phone reads them (boards 189 and
/// 190): from what the workspace holds and the copy each view last read,
/// answered at once; the note without its ID, taken away and refused while
/// `phone_tab_note` is off; none of them sent, and each refused, while
/// `phone_tab_views` is off, one of no tab running Claude refused always.
#[test]
fn the_phone_reads_a_tabs_pr_ticket_and_note() {
    let server = TestServer::start();
    server.attach(100, 30).wait_text("$");
    server.ok(&["new-tab", "-d", "-n", "plain"]);
    let plain = server.list()["sessions"][0]["tabs"][1]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let pane = claude_pane(&server);
    common::write_settings(
        &server.home,
        json!({ "phone": true, "phone_tab_note": true }),
    );

    // The copies M-v and M-i last read, and the tab's note.
    let cache = server.home.join(".cache/switchboard");
    std::fs::create_dir_all(cache.join("pr-view")).unwrap();
    let check = |name: &str, conclusion: &str| json!({ "__typename": "CheckRun", "name": name, "status": "COMPLETED", "conclusion": conclusion });
    let pr = json!({
        "number": 41, "title": "Time the redraw", "url": "https://github.com/acme/notes/pull/41",
        "state": "OPEN", "body": "Both fixture sets.",
        "last": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": { "nodes": [
            check("Clippy", "FAILURE"), check("Formatting", "SUCCESS"),
        ] } } } }] },
    });
    std::fs::write(cache.join("pr-view/acme%notes#41.json"), pr.to_string()).unwrap();
    let issues = cache.join("ticket-view/issues/acme/notes");
    std::fs::create_dir_all(&issues).unwrap();
    let issue = json!({ "number": 163, "title": "Time it on both", "body": "Today it reads one.", "state": "open" });
    std::fs::write(issues.join("163.json"), issue.to_string()).unwrap();
    std::fs::create_dir_all(server.home.join("Notes")).unwrap();
    std::fs::write(
        server.home.join("Notes/Redraw.md"),
        "# Redraw\n- [ ] Time it\n<!-- note-id: n-0123456789ab -->\n",
    )
    .unwrap();

    // One of a tab running no Claude is none of the phone's.
    server.ok(&["set", "-t", &plain, "@tab_ticket", "acme/notes#7"]);
    let mut phone = Phone::connect(&server);
    let first = phone.until("the tab", |h| {
        h["tabs"][0].is_object() && h["tickets"].is_array()
    });
    assert_eq!(first["tabs"][0]["pr"], Value::Null, "{first}");
    assert_eq!(first["tickets"], json!([]), "{first}");

    server.ok(&["set", "-t", &pane, "@tab_prs", "acme/notes#41"]);
    server.ok(&["set", "-t", &pane, "@tab_prs_made", "acme/notes#41"]);
    server.ok(&["set", "-t", &pane, "@tab_ticket", "acme/notes#163"]);
    server.ok(&["set", "-t", &pane, "@tab_note", "Redraw.md"]);
    phone.until("its PR, ticket and note", |h| {
        let tab = &h["tabs"][0];
        tab["pr"] == "acme/notes#41"
            && tab["ticket"] == "acme/notes#163"
            && tab["note"] == "Redraw.md"
            && ["prs", "tickets", "notes"]
                .iter()
                .all(|k| h[k][0].is_object())
    });

    let read = |phone: &mut Phone, kind: &str, id: &str| phone.ask(json!({"type": kind, kind: id}));
    let pr = read(&mut phone, "pr", "acme/notes#41")["pr"].clone();
    assert_eq!(pr["pr"]["title"], "Time the redraw", "{pr}");
    assert_eq!(pr["text"], "Both fixture sets.");
    let counted = json!({"passed": 1, "failed": 1, "running": 0});
    assert_eq!(pr["pr"]["checks"], counted, "{pr}");
    assert_eq!(pr["checks"][0]["name"], "Clippy");
    let ticket = read(&mut phone, "ticket", "acme/notes#163")["ticket"].clone();
    assert_eq!(ticket["ticket"]["title"], "Time it on both", "{ticket}");
    assert_eq!(ticket["ticket"]["state"], "open");
    assert_eq!(ticket["text"], "Today it reads one.");
    let note = read(&mut phone, "note", "Redraw.md")["note"].clone();
    assert_eq!(note["note"]["title"], "Redraw", "{note}");
    assert_eq!(note["text"], "# Redraw\n- [ ] Time it\n");
    let plains = read(&mut phone, "ticket", "acme/notes#7");
    assert_eq!(plains["type"], "refused", "{plains}");

    // The note is taken away as phone_tab_note goes off, and refused.
    common::write_settings(&server.home, json!({ "phone": true }));
    let off = phone.until("the note gone", |h| h["notes"] == json!([]));
    assert_eq!(off["tabs"][0]["ticket"], "acme/notes#163", "{off}");
    phone.until("its tab without it", |h| h["tabs"][0]["note"].is_null());
    let note = read(&mut phone, "note", "Redraw.md");
    assert_eq!(note["type"], "refused", "{note}");

    // With phone_tab_views off none is sent and nothing is read.
    common::write_settings(
        &server.home,
        json!({ "phone": true, "phone_tab_views": false }),
    );
    phone.until("the views gone", |h| {
        h["prs"] == json!([]) && h["tickets"] == json!([])
    });
    let pr = read(&mut phone, "pr", "acme/notes#41");
    assert_eq!(pr["type"], "refused", "{pr}");
}

/// A tab's ticket read again for the phone (src/remote/tab_reads.rs): a
/// Linear project edited since M-i last read it shows the edit once the
/// read as the view opens answers, which its line's change tells, and M-i's
/// cache file holds it; opening it again within the minute reads nothing,
/// `read-again` ("Read it again") reads at once, and with Settings' `linear` off
/// the view keeps its copy and says it isn't read again.
#[cfg(feature = "net")]
#[test]
fn the_phone_reads_a_tabs_ticket_again_as_it_opens_and_on_read_it_again() {
    use crate::common::http::{Fake, Reply};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let reads = Arc::new(AtomicUsize::new(0));
    let linear = Fake::linear("test-key", {
        let reads = reads.clone();
        move |request| {
            let answer = if request.query().contains("project(id") {
                let n = reads.fetch_add(1, Ordering::SeqCst) + 1;
                json!({ "data": { "project": {
                    "name": "Speed", "url": "https://linear.app/acme/project/speed",
                    "content": format!("Edited in Linear, read {n}."),
                    "status": { "name": "Started", "type": "started" },
                } } })
            } else {
                json!({ "data": {} })
            };
            Some(Reply::json(200, answer))
        }
    });
    let server = TestServer::start_with_env(&[
        ("LINEAR_API_KEY", "test-key"),
        ("SWITCHBOARD_LINEAR_API", &linear.graphql_url()),
    ]);
    server.attach(100, 30).wait_text("$");
    let pane = claude_pane(&server);
    common::write_settings(&server.home, json!({ "phone": true }));
    let file = server
        .home
        .join(".cache/switchboard/ticket-view/project-P-ENG-4.json");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        json!({ "name": "Speed", "content": "As M-i read it." }).to_string(),
    )
    .unwrap();

    let mut phone = Phone::connect(&server);
    server.ok(&["set", "-t", &pane, "@tab_ticket", "project:P-ENG-4"]);
    phone.until("the ticket", |h| h["tickets"][0].is_object());
    let read = |phone: &mut Phone| {
        let wanted = json!({"type": "ticket", "ticket": "project:P-ENG-4"});
        phone.ask(wanted)["ticket"].clone()
    };
    // The read answered: its line says when, and none is under way.
    let read_after = |phone: &mut Phone, before: &Value| -> Value {
        let held = phone.until("the read", |h| {
            let read = &h["tickets"][0]["read"];
            read["reading"] == false && read["at"].is_i64() && read["at"] != *before
        });
        held["tickets"][0]["read"]["at"].clone()
    };

    // The copy M-i last read at once, and the edit once the read answers.
    let before = phone.held["tickets"][0]["read"]["at"].clone();
    assert_eq!(read(&mut phone)["text"], "As M-i read it.");
    let at = read_after(&mut phone, &before);
    let edited = read(&mut phone);
    assert_eq!(edited["text"], "Edited in Linear, read 1.");
    assert_eq!(edited["ticket"]["read"]["failed"], Value::Null);
    assert_eq!(
        switchboard::util::read_json(&file).unwrap()["content"],
        "Edited in Linear, read 1."
    );
    assert_eq!(reads.load(Ordering::SeqCst), 1, "opened twice, read once");

    // Read it again: at once.
    let on = json!({"type": "ticket", "ticket": "project:P-ENG-4"});
    said(phone.run("read-again", on.clone(), &[]));
    read_after(&mut phone, &at);
    assert_eq!(read(&mut phone)["text"], "Edited in Linear, read 2.");

    // With Linear off: the copy, and why it isn't read again.
    common::write_settings(&server.home, json!({ "phone": true, "linear": false }));
    wait_until(&server, "why it isn't read again", || {
        let failed = read(&mut phone)["ticket"]["read"]["failed"].clone();
        failed.as_str().is_some_and(|f| f.contains("Linear is off"))
    });
    phone.run("read-again", on, &[]);
    assert_eq!(read(&mut phone)["text"], "Edited in Linear, read 2.");
    assert_eq!(reads.load(Ordering::SeqCst), 2);

    // Another of Linear's in the tab's name never stands in for the one
    // chosen, which is the one its row lists.
    server.ok(&["set", "-t", &pane, "@tab_name", "ENG-42 redraw"]);
    assert_eq!(read(&mut phone)["text"], "Edited in Linear, read 2.");
}

/// A tab's ticket view on the phone read again (assets/phone/app.js,
/// boards 189 and 190), run in Node over a page made of plain objects: a
/// read that failed says so in a dim line under the header with when the
/// copy was last read; ⋯'s "Read it again" asks the computer at once and
/// says it reads; and a read answered, which the stream counts, asks for
/// the view again, which redraws in place; skipped without Node.
#[test]
fn a_tabs_ticket_view_reads_again_from_its_menu_and_redraws_when_read() {
    let script = [PRELUDE, COMPUTER].concat()
        + r##"let body_now = "As M-i read it.";
let read = { reading: false, failed: "Couldn't read it again.", at: Date.now() - 5 * 60000 };
const ticket = () => ({ id: "project:P-ENG-4", title: "Speed", url: "", line: "Started", state: "working", read });
ctx.history = { state: null, replaceState() {}, pushState(s) { ctx.history.state = s; }, back() {} };
ctx.window.innerWidth = 400;
computer.answer = (m) => (m.type === "ask" ? { type: "ticket", ticket: { ticket: ticket(), text: body_now } } : done(""));
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
const speed = { index: 2, pane: "%12", name: "speed", state: "idle", words: "idle", ticket: "project:P-ENG-4" };
const listed = () => tell([speed], { views: [], tickets: [ticket()] });
listed();
vm.runInContext('openTab("12"); openPanel(); openView("tab:ticket");', ctx);
const of = (cls) => body.all((x) => x.className.split(" ").includes(cls));
const settle = () => new Promise((r) => setImmediate(r));
const out = [];
(async () => {
  await settle();
  timers.splice(0).forEach((f) => f && f());
  out.push("stale=" + of("tv-stale").map((x) => x.text).join("|"));
  of("tab-menu")[0].fire("click");
  out.push("menu=" + of("menu-option").map((x) => x.text).join("|"));
  read = { reading: true, failed: null, at: Date.now() - 5 * 60000 };
  of("menu-option")[0].fire("click");
  await settle();
  listed();
  await settle();
  out.push("toast=" + of("toast").map((x) => x.text).join("|") + " stale=" + of("tv-stale").length);
  // The ticket read again there: its line changes, and the view is asked for again.
  body_now = "Edited in Linear.";
  read = { reading: false, failed: null, at: Date.now() };
  listed();
  await settle();
  await settle();
  out.push("text=" + of("tv-text")[0].text + " said=" + computer.said.join(","));
  console.log(out.join("\n"));
})();
"##;
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "stale=Couldn't read it again. Last read 5m ago.",
            "menu=Read it again",
            "toast=Reading it again… stale=0",
            r#"text=Edited in Linear. said=ask ticket {"ticket":"project:P-ENG-4"},read-again ticket project:P-ENG-4 {},ask ticket {"ticket":"project:P-ENG-4"},ask ticket {"ticket":"project:P-ENG-4"}"#,
        ],
        "{stdout}"
    );
}

/// A tab's note still being read, or whose read was lost, as the phone goes
/// from one stream to another is read again on the new one, and what the old
/// stream loses after that is left out; skipped without Node.
#[test]
fn a_tabs_view_whose_read_was_lost_is_read_again_on_the_next_stream() {
    let script = [PRELUDE, COMPUTER].concat()
        + r##"const note = { id: "Redraw.md", title: "Redraw", line: "", state: "", read: { at: 1, reading: false, failed: null } };
ctx.history = { state: null, replaceState() {}, pushState(s) { ctx.history.state = s; }, back() {} };
ctx.window.innerWidth = 400;
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
const listed = () => tell([{ index: 2, pane: "%12", name: "notes", state: "idle", words: "idle", note: "Redraw.md" }], { views: [], notes: [note] });
const of = (cls) => body.all((x) => x.className.split(" ").includes(cls));
const settle = () => new Promise((r) => setTimeout(r, 5));
const shown = (when) => console.log(when + "=" + of("tab-view").map((x) => x.text).join("|") + " asked=" + computer.said.length);
(async () => {
  listed();
  computer.answer = () => null;
  vm.runInContext('openTab("12"); openPanel(); openView("tab:note");', ctx);
  await settle();
  shown("waiting");
  const old = source;
  computer.answer = () => ({ type: "note", note: { note, text: "Drawn once." } });
  vm.runInContext("listen()", ctx);
  listed();
  await settle();
  shown("next stream");
  old.onerror();
  await settle();
  shown("old one lost");
  computer.answer = () => null;
  vm.runInContext('state.tabView = null; loadTabView("tab:note")', ctx);
  await settle();
  source.onerror();
  await settle();
  shown("lost");
  computer.answer = () => ({ type: "note", note: { note, text: "Drawn twice." } });
  vm.runInContext("listen()", ctx);
  listed();
  await settle();
  shown("back");
  process.exit(0);
})();
"##;
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "waiting=Loading… asked=1",
            "next stream=Drawn once. asked=2",
            "old one lost=Drawn once. asked=2",
            "lost=Lost the computer before it answered. asked=3",
            "back=Drawn twice. asked=4",
        ],
        "{stdout}"
    );
}

/// An open PR's view is asked for again as its read ends or the PR changes,
/// never for the lookups' newer time alone, which would have GitHub read
/// again each minute; skipped without Node.
#[test]
fn an_open_prs_view_is_read_again_only_as_the_pr_changes() {
    let script = [PRELUDE, COMPUTER].concat()
        + r##"let read = { at: 1, reading: true, failed: null };
let title = "Speed";
const pr = () => ({ id: "acme/web#41", title, url: "", line: "open", state: "open", review: null, checks: { passed: 1, failed: 0, running: 0 }, in_merge_queue: false, read });
ctx.history = { state: null, replaceState() {}, pushState(s) { ctx.history.state = s; }, back() {} };
ctx.window.innerWidth = 400;
computer.answer = () => ({ type: "pr", pr: { pr: pr(), checks: [], text: "" } });
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
const listed = async () => {
  const all = wire([{ index: 2, pane: "%12", name: "speed", state: "idle", words: "idle", pr: "acme/web#41" }], { views: [] });
  all.messages[1].parts.find((p) => p.type === "prs").prs = [pr()];
  heard(all);
  await new Promise((r) => setTimeout(r, 5));
  return computer.said.length;
};
(async () => {
  read = { ...read, reading: false };
  await listed();
  read = { ...read, reading: true };
  vm.runInContext('openTab("12"); openPanel(); openView("tab:pr");', ctx);
  await new Promise((r) => setTimeout(r, 5));
  console.log("open=" + computer.said.length);
  read = { ...read, reading: false };
  console.log("read=" + (await listed()));
  read = { ...read, at: 2 };
  console.log("looked up=" + (await listed()));
  title = "Speed it up";
  console.log("changed=" + (await listed()));
  process.exit(0);
})();
"##;
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        ["open=1", "read=2", "looked up=2", "changed=3"],
        "{stdout}"
    );
}

/// A tab's own views in the panel (assets/phone/app.js, boards 189 and
/// 190), run in Node over a page made of plain objects: the swipe from a
/// channel's right edge opens the panel full screen, with no strip, on its
/// list, the tab's section on top, reading nothing; a tap on a row opens
/// its view, read from its route; ‹ shows the list again, the view shown
/// marked; a swipe right on an open view moves the view and the list as
/// one and puts the whole panel away; a tab with none opens on the list
/// saying so, and with its views off the swipe opens mission control's list
/// beside the strip, as before; skipped without Node.
#[test]
fn the_swipe_opens_a_tabs_list_and_a_swipe_on_a_view_puts_the_panel_away() {
    let script = [PRELUDE, COMPUTER].concat()
        + r##"let popstate = null;
ctx.history = {
  state: null,
  replaceState() {},
  pushState(s) { ctx.history.state = s; },
  back() { ctx.history.state = null; popstate(); },
};
ctx.window.innerWidth = 400;
ctx.window.addEventListener = (name, f) => { if (name === "popstate") popstate = f; };
const read = { at: 1, reading: false, failed: null };
const time = { id: "acme/notes#163", title: "Time it", url: "", line: "open", state: "open", read };
const redraw = { id: "Redraw.md", title: "Redraw", line: "", state: "", read };
computer.answer = (m) => {
  if (m.type !== "ask") return done("");
  return m.wanted.type === "ticket" ? { type: "ticket", ticket: { ticket: time, text: "Today it reads one." } } : { type: "note", note: { note: redraw, text: "# Redraw" } };
};
vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
const idle = { state: "idle", words: "idle" };
const send = (without) => tell(
  [
    { ...idle, index: 2, pane: "%12", name: "stable note IDs", ticket: "acme/notes#163", note: "Redraw.md" },
    { ...idle, index: 3, pane: "%13", name: "uncommitted" },
  ],
  { without, tickets: [time], notes: [redraw], views: [{ key: "ci", title: "CI", line: "1 failing", needs: 1, state: "failed" }] },
);
send([]);
vm.runInContext("openTab('12'); edgeSwipe();", ctx);
const of = (cls) => body.all((x) => x.className.split(" ").includes(cls));
const settle = () => new Promise((r) => setImmediate(r));
const swipe = () => {
  const at = (x, type) => ({ type, timeStamp: 0, touches: type === "touchend" ? [] : [{ clientX: x, clientY: 300 }] });
  app.fire("touchstart", at(395, "touchstart"));
  app.fire("touchmove", at(380, "touchmove"));
  app.fire("touchmove", at(100, "touchmove"));
  app.fire("touchend", at(100, "touchend"));
  timers.splice(0).forEach((f) => f && f());
};
const list = () => of("panel")[0].kids[1].kids.map((k) => k.text).join("|");
const out = [];
(async () => {
  swipe();
  await settle();
  out.push("opened=" + of("panel-layer")[0].className + " views=" + of("panel-view").length + " read=" + computer.said.length + " list=" + list());
  body.all((x) => x.attrs["data-tab-view"] === "ticket")[0].fire("click");
  timers.splice(0).forEach((f) => f && f());
  await settle();
  const screen = of("panel-view")[0];
  out.push("layer=" + of("panel-layer")[0].className + " in=" + screen.parent.className + " head=" + screen.kids[0].text + " read=" + computer.said.join(","));
  out.push("body=" + screen.kids[1].text);
  screen.all((x) => x.attrs["aria-label"] === "Back to the views")[0].fire("click");
  timers.splice(0).forEach((f) => f && f());
  out.push("views=" + of("panel-view").length + " list=" + list());
  out.push("held=" + of("shown").map((r) => r.attrs["data-tab-view"]).join(","));
  body.all((x) => x.attrs["data-tab-view"] === "note")[0].fire("click");
  timers.splice(0).forEach((f) => f && f());
  await settle();
  out.push("note=" + of("panel-view")[0].kids[0].text + " read=" + computer.said.join(","));
  // A swipe right from the note's left edge: the panel, with the note in
  // it, follows the finger, and let go past a third it all goes away.
  const note = of("panel-view")[0];
  const panel = of("panel")[0];
  note.offsetWidth = 400;
  const at = (x, type) => ({ type, timeStamp: 0, touches: type === "touchend" ? [] : [{ clientX: x, clientY: 300 }] });
  note.fire("touchstart", at(10, "touchstart"));
  note.fire("touchmove", at(30, "touchmove"));
  note.fire("touchmove", at(250, "touchmove"));
  out.push("mid=" + panel.style.transform + " note=" + (note.style.transform || "none") + " in=" + note.parent.className);
  note.fire("touchend", at(250, "touchend"));
  timers.splice(0).forEach((f) => f && f());
  out.push("away=" + of("panel-layer").length + " " + vm.runInContext("state.panel", ctx) + " " + ctx.history.state);
  vm.runInContext("openTab('13')", ctx);
  timers.splice(0).forEach((f) => f && f());
  swipe();
  out.push("none=" + of("panel-view").length + " list=" + list());
  // Its views turned off on the computer.
  vm.runInContext("closePanel()", ctx);
  send(["read-again"]);
  timers.splice(0).forEach((f) => f && f());
  swipe();
  out.push("off=" + of("panel-layer")[0].className + " list=" + list());
  // The tab's views turned off while the panel shows: board 185's look again.
  vm.runInContext("closePanel(); openTab('12')", ctx);
  send([]);
  timers.splice(0).forEach((f) => f && f());
  swipe();
  await settle();
  send(["read-again"]);
  timers.splice(0).forEach((f) => f && f());
  out.push("gone=" + of("panel-layer")[0].className + " " + of("panel")[0].kids[0].text);
  console.log(out.join("\n"));
})();
"##;
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "opened=panel-layer whole views=0 read=0 list=Tab 2 · stable note IDs◇Ticket #163open✎NoteRedraw|Mission control|✕CI11 failing",
            r#"layer=panel-layer whole in=panel head=‹Issue #163tab 2⋯ read=ask ticket {"ticket":"acme/notes#163"}"#,
            "body=Time itopenToday it reads one.",
            "views=0 list=Tab 2 · stable note IDs◇Ticket #163open✎NoteRedraw|Mission control|✕CI11 failing",
            "held=ticket",
            r#"note=‹Redrawtab 2 read=ask ticket {"ticket":"acme/notes#163"},ask note {"note":"Redraw.md"}"#,
            "mid=translateX(240px) note=none in=panel",
            "away=0 null null",
            "none=0 list=Tab 3 · uncommittedNo PR, ticket or note yet.|Mission control|✕CI11 failing",
            "off=panel-layer list=✕CI11 failing",
            "gone=panel-layer ›Mission control",
        ],
        "{stdout}"
    );
}

/// The Autopilot view on the phone (board 200): its run carried with it for
/// its card, its columns with what needs you first, and Pause and Resume
/// among its own options, Resume asking first.
#[test]
fn the_autopilot_view_carries_its_run_and_pauses_and_resumes_from_the_phone() {
    let notes = common::TempDir::new("sbn");
    std::fs::write(
        notes.path().join("Work.md"),
        "# Work\n\n- [ ] First thing\n",
    )
    .unwrap();
    let server = TestServer::start_with_env(&[("NOTES_DIR", notes.path().to_str().unwrap())]);
    common::write_settings(
        &server.home,
        json!({"phone": true, "notifications": false, "tips": false, "github": false, "linear": false}),
    );
    common::stand_in::Claude::new().install(&server.home.join("bin"));
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let ok = std::process::Command::new("git")
            .args(args)
            .current_dir(&repo)
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    };
    git(&["init", "-q"]);
    git(&["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-q",
        "--allow-empty",
        "-m",
        "start",
    ]);
    let repo = repo.canonicalize().unwrap();
    std::fs::write(
        server.home.join(".config/switchboard/repos.json"),
        json!({ repo.join(".git").to_str().unwrap(): { "lands": "auto-merge", "tickets": "notes" } })
            .to_string(),
    )
    .unwrap();
    let mut phone = Phone::connect(&server);
    let pilot = |h: &Value| view(h, "autopilot");
    // Off, it holds no run and nothing starts it.
    let off = phone.until("the view", |h| !pilot(h).is_null());
    assert_eq!(pilot(&off)["holds"]["run"], Value::Null, "{off}");
    assert_eq!(pilot(&off)["offers"], json!([]), "{off}");

    let fields = json!({
        "note": "Work.md", "repo": repo.to_str().unwrap(), "target": "",
        "slots": 2, "cap": 3, "limit": "$5",
        "ready_only": false, "land_without_asking": false, "hands_free": false,
        "skipped": [], "skipped_of": "", "taken_back": [],
    });
    server.ok(&["autopilot-start", &fields.to_string()]);
    let on = phone.until("its run", |h| {
        pilot(h)["holds"]["run"].is_object() && pilot(h)["groups"][0].is_object()
    });
    let a = pilot(&on);
    let run = &a["holds"]["run"];
    assert_eq!(run["paused"], false, "{run}");
    assert_eq!(run["tabs_at_once"], 2);
    assert_eq!(run["spend_limit"], 5.0);
    assert!(run["spent"].is_number(), "{run}");
    assert!(run["done_by"].is_string(), "{run}");
    // Its items under its columns, never under the view's headings.
    let titles: Vec<&str> = a["groups"]
        .as_array()
        .unwrap()
        .iter()
        .map(|g| g["title"].as_str().unwrap())
        .collect();
    assert_eq!(titles, ["Next up"], "{a}");
    let pause = &a["offers"][0];
    assert_eq!(pause["words"], "Pause: open no more tabs for now", "{a}");
    assert_eq!(pause["action"], "pause-autopilot");
    assert_eq!(pause["asks"], false, "Pause runs at once");

    let on = json!({"type": "view", "view": "autopilot"});
    let done = said(phone.run("pause-autopilot", on.clone(), &[]));
    assert_eq!(done, "Paused");
    let paused = phone.until("it paused", |h| pilot(h)["holds"]["run"]["paused"] == true);
    let a = pilot(&paused);
    let run = &a["holds"]["run"];
    assert!(run["paused_at"].as_i64().unwrap() > 0, "{a}");
    let resume = &a["offers"][0];
    assert_eq!(resume["action"], "resume-autopilot");
    assert_eq!(resume["asks"], true, "Resume asks first: {resume}");
    // What was offered before is gone.
    refused(phone.run("pause-autopilot", on.clone(), &[]));

    let Outcome::Asks { question } = phone.run("resume-autopilot", on, &[]) else {
        panic!("Resume asked nothing");
    };
    phone.frontend.asked += 1;
    let request = RequestId(phone.frontend.asked);
    phone.frontend.say(FrontendMessage::Answer {
        request,
        question: question.id,
        answer: Answer::Choice {
            value: "yes".into(),
        },
    });
    assert_eq!(said(phone.frontend.outcome()), "Resumed");
    phone.until("it going on", |h| {
        pilot(h)["holds"]["run"]["paused"] == false
    });
}

/// Autopilot's card in assets/phone/app.js (board 200): its state, tabs at
/// once, spend and the line saying when it is done over its columns; Pause
/// sent at once, Resume asked first; at its limit red with no button; off,
/// saying so with nothing to start it; skipped without Node.
#[test]
fn the_autopilot_view_draws_its_card_and_resume_asks_first() {
    let script = [PRELUDE, COMPUTER].concat()
        + r##"vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
vm.runInContext(`state.me = { paired: true, computer: "studio" }; listen();`, ctx);
const run = (over) => ({ type: "autopilot", run: { note: "Work", paused: false, paused_at: null, away: false, held: null, said: "", tabs_at_once: 3, spent: 4.1, spend_limit: 20, weekly: null, done_by: "done by about 11:11 AM · 16 left · 2 wait on you", ...over } });
const PAUSE = [{ label: "Pause: open no more tabs for now", action: "pause-autopilot" }];
const RESUME = [{ label: "Resume", action: "resume-autopilot", asks: true }];
const view = (holds, offers) => tell(
  [{ index: 2, pane: "%12", name: "stable note IDs", state: "idle", words: "idle" }],
  { without: ["read-again"], views: [{ key: "autopilot", title: "Autopilot", line: "", needs: 1, state: "needs_you", holds, offers, groups: [
    { title: "Waiting on you", items: [{ id: "a1", title: "review PR 41", detail: "tab 6", state: "needs_you" }] },
    { title: "Blocked", items: [{ id: "a5", title: "Notes in the relay", detail: "after: Pin", state: "idle" }] },
  ] }] },
);
view(run({}), PAUSE);
vm.runInContext("openTab('12')", ctx);
const question = { id: 3, words: "Resume autopilot? It takes the next item up in a new tab." };
computer.answer = (m) => (m.type === "ask" ? { type: "offers", offers: [] } : m.action === "resume-autopilot" ? { type: "asks", question } : done("Paused"));
const tick = () => new Promise((r) => setImmediate(r));
const button = (label) => body.all((x) => x.tag === "button" && x.text === label)[0];
const card = () => body.all((x) => (x.className || "").split(" ")[0] === "pilot")[0];
const out = [];
(async () => {
  app.all((x) => x.attrs["aria-label"] === "Tab 2's menu")[0].fire("click");
  button("Mission control›").fire("click");
  body.all((x) => x.attrs["data-view"] === "autopilot")[0].fire("click");
  out.push("card=" + card().className + " " + card().text);
  out.push("labels=" + body.all((x) => (x.className || "").startsWith("label ")).map((l) => l.className + ":" + l.text).join("|"));
  card().all((x) => x.attrs["data-pilot"] === "pause")[0].fire("click");
  await tick();
  out.push("paused=" + computer.ran().join(","));
  view(run({ paused: true, done_by: null }), RESUME);
  card().all((x) => x.attrs["data-pilot"] === "resume")[0].fire("click");
  await tick();
  out.push("asks=" + body.text.includes("Resume autopilot? It takes the next item up in a new tab. [Y/n]") + " ran=" + computer.ran().pop());
  button("Yes").fire("click");
  await tick();
  out.push("resumed=" + computer.ran().pop());
  // The phone put away while it asks: the question goes with its stream.
  view(run({ paused: true, done_by: null }), RESUME);
  card().all((x) => x.attrs["data-pilot"] === "resume")[0].fire("click");
  await tick();
  vm.runInContext("listen()", ctx);
  view(run({ paused: true, done_by: null }), RESUME);
  question.id = 4;
  button("Yes").fire("click");
  await tick();
  await tick();
  out.push("back=" + computer.ran().slice(-2).join(","));
  view(run({ spent: 20, done_by: null }), PAUSE);
  out.push("limited=" + card().className + " " + card().text + " buttons=" + card().all((x) => x.tag === "button").length);
  view({ type: "autopilot", run: null }, []);
  out.push("off=" + card().text + " buttons=" + card().all((x) => x.tag === "button").length);
  console.log(out.join("\n"));
})();
"##;
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "card=pilot on3 at once$4.10 of $20Done by about 11:11 AM · 16 left · 2 wait on youPause",
            "labels=label needs:Waiting on you1|label failed:Blocked1",
            "paused=pause-autopilot view autopilot {}",
            "asks=true ran=resume-autopilot view autopilot {}",
            "resumed=answer to 3 yes",
            "back=resume-autopilot view autopilot {},answer to 4 yes",
            "limited=pilot limited limited3 at once$20 of $20At its limit: takes nothing new today buttons=0",
            "off=Autopilot is offStart it from mission control on the computer. buttons=0",
        ],
        "{stdout}"
    );
}

/// The drawer's repository filter (assets/phone/app.js's `repoSheet` and
/// `elsewhere`), run in Node over the preview's made-up tabs, which span
/// three repositories: the chip's sheet lists them with their counts and
/// Every repository last; filtered to one, its tabs keep their groups, a
/// waiting tab of another shows under Elsewhere naming its repository, and
/// the rest fold under a closed Other repos line with their count; the
/// filter outlives a reload, the search covers every tab, and Every
/// repository brings the drawer back as it was; skipped without Node.
#[cfg(feature = "net")]
#[test]
fn the_drawers_repository_filter_folds_the_others_and_keeps_what_needs_you() {
    use switchboard::demo::phone;
    let now = 1_800_000_000_000;
    let tabs = phone::tabs(now);
    let parts = json!([
        phone::tabs_held(&tabs, now),
        { "type": "panes", "panes": phone::panes_held(&tabs) },
    ]);
    let script = [PRELUDE, COMPUTER].concat()
        + &format!("const PARTS = {parts};\n")
        + r#"
const store = { data: {}, getItem(k) { return k in this.data ? this.data[k] : null; }, setItem(k, v) { this.data[k] = String(v); }, removeItem(k) { delete this.data[k]; } };
ctx.localStorage = store;
const base = Object.assign({}, ctx);
const load = (c) => {
  app.replaceChildren();
  body.replaceChildren();
  vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), c);
  vm.runInContext("state.me = { paired: true, computer: 'studio' }; listen();", c);
  heard({ stream: "stream", messages: [{ type: "state", change: 1, parts: PARTS }] });
};
let c = ctx;
load(c);
const heads = () => app.all((x) => x.attrs["data-stage"]).map((x) => x.text + (x.attrs["aria-expanded"] === "false" ? "*" : "")).join(",");
const repoOf = (n) => PARTS[0].tabs.find((t) => String(t.id) === n).repository;
const rows = () => app.all((x) => x.attrs["data-pane"]).map((x) => repoOf(x.attrs["data-pane"])).join(",");
const chip = () => app.all((x) => x.className === "repo-chip")[0];
const pick = (repo) => body.all((x) => x.attrs["data-repo"] === repo)[0].fire("click");
const out = [];
const before = heads();
out.push("chip=" + chip().text);
chip().fire("click");
out.push("sheet=" + body.all((x) => x.attrs["data-repo"] !== undefined).map((x) => x.kids.map((k) => k.text).join(":")).join(","));
pick("api");
out.push("chip=" + chip().text + " kept=" + store.data["drawer-repo"]);
out.push("heads=" + heads());
out.push("rows=" + rows());
out.push("named=" + app.all((x) => x.className === "sub where-line").map((x) => x.text).join(","));
app.all((x) => x.attrs["data-stage"] === "other-repos")[0].fire("click");
out.push("opened=" + rows());
// Reloaded: the page's script run again over the same storage.
c = vm.createContext(Object.assign({}, base));
load(c);
out.push("reloaded=" + chip().text + " " + heads());
vm.runInContext("state.search = 'web'; drawer();", c);
out.push("search=" + rows());
vm.runInContext("state.search = ''; drawer();", c);
chip().fire("click");
pick("");
out.push("cleared=" + chip().text + " same=" + (heads() === before) + " kept=" + store.data["drawer-repo"]);
console.log(out.join("\n"));
"#;
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "chip=All repos",
            // Most tabs first, each with its count, and every tab last.
            "sheet=web:10,api:9,docs:4,Every repository:23",
            "chip=api kept=api",
            "heads=▾ Needs you2,▾ Working1,▾ Monitoring1,▾ CI loop1,▾ In merge queue1,▾ Landing1,▾ Idle1,▾ Reminders1,Elsewhere4,▸ Other repos10*",
            // The waiting web tabs above the fold; a finished one folds away.
            "rows=api,api,api,api,api,api,api,api,api,web,web,web,web",
            "named=repository web,repository web,repository web,repository web",
            "opened=api,api,api,api,api,api,api,api,api,web,web,web,web,web,docs,web,web,docs,web,docs,web,web,docs",
            "reloaded=api ▾ Needs you2,▾ Working1,▾ Monitoring1,▾ CI loop1,▾ In merge queue1,▾ Landing1,▾ Idle1,▾ Reminders1,Elsewhere4,▸ Other repos10*",
            // A search past the filter: every web tab, and an api one naming it.
            "search=web,web,web,web,web,web,web,web,api,web,web",
            "cleared=All repos same=true kept=undefined",
        ],
        "{stdout}"
    );
}

/// The computer's name and color (src/phone/identity.rs): the manifest,
/// the page and the icons served with phone.json's `name`, one color a
/// name, and the name in front of every push's title.
#[test]
fn the_manifest_names_the_computer_in_its_own_color() {
    use switchboard::phone::identity;
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/phone");
    let template = std::fs::read_to_string(root.join("manifest.webmanifest")).unwrap();
    let manifest: Value = serde_json::from_str(&identity::manifest(&template, "work")).unwrap();
    assert_eq!(manifest["name"], "Switchboard · work");
    assert_eq!(manifest["short_name"], "work");
    assert_eq!(manifest["theme_color"], identity::background("work"));
    assert_eq!(manifest["start_url"], "/", "the rest kept");
    // One color a name, always the same, and two names two colors.
    assert_eq!(identity::color("work"), identity::color("work"));
    assert_ne!(identity::color("work"), identity::color("home"));
    assert_ne!(identity::background("work"), identity::background("home"));
    assert!(identity::HUES.contains(&identity::color("work")));
    // The page's title and home-screen title.
    let page = identity::page(
        &std::fs::read_to_string(root.join("index.html")).unwrap(),
        "work",
    );
    assert!(page.contains("<title>Switchboard · work</title>"), "{page}");
    assert!(page.contains(r#"<meta name="apple-mobile-web-app-title" content="work">"#));
    // The icons tinted, at their size, a name's the same each time.
    let art = std::fs::read(root.join("icon-192.png")).unwrap();
    let work = identity::png(&art, "work");
    let home = identity::png(&art, "home");
    assert_ne!(work, art);
    assert_ne!(work, home);
    assert_eq!(work, identity::png(&art, "work"));
    let size = |png: &[u8]| {
        let img = image::load_from_memory(png).unwrap();
        (img.width(), img.height())
    };
    assert_eq!(size(&work), size(&art));
    let svg = std::fs::read_to_string(root.join("icon.svg")).unwrap();
    assert!(identity::svg(&svg, "work").contains(&identity::background("work")));
    // Every push's title starts with the computer's name.
    assert_eq!(
        identity::push_title("work", 3, "Fix the build"),
        "work · Tab 3 · Fix the build"
    );
    assert!(identity::test_title("work").starts_with("work · "));
}

/// Disconnect this phone (src/phone/pairing.rs's `disconnect_in`): the
/// device asking loses its pairing and its push subscriptions, so its
/// cookie no longer passes the guard, another phone keeps both, and a
/// phone naming any device but itself is refused with nothing changed.
#[test]
fn a_phone_disconnects_itself_and_no_other() {
    use switchboard::phone::{guard, pairing};
    let dir = common::TempDir::new("phone-disconnect");
    let device = |name: &str, token: &str| json!({"device": name, "token": pairing::token_hash(token), "paired": 1});
    std::fs::write(
        dir.path().join("devices.json"),
        json!([device("my-phone", "mine"), device("my-tablet", "theirs")]).to_string(),
    )
    .unwrap();
    std::fs::write(
        dir.path().join("push.json"),
        json!([
            {"device": "my-phone", "endpoint": "https://push.example/a"},
            {"device": "my-tablet", "endpoint": "https://push.example/b"},
        ])
        .to_string(),
    )
    .unwrap();
    let cookie = |token: &str| format!("{}={token}", guard::COOKIE);
    let devices = || pairing::devices_in(dir.path());
    let pushes = || -> Vec<String> {
        let v: Value =
            serde_json::from_str(&std::fs::read_to_string(dir.path().join("push.json")).unwrap())
                .unwrap();
        v.as_array()
            .unwrap()
            .iter()
            .map(|s| s["device"].as_str().unwrap().to_string())
            .collect()
    };

    // Another device's name: refused, nothing changed.
    assert!(pairing::disconnect_in(dir.path(), "my-phone", "my-tablet").is_err());
    assert!(pairing::disconnect_in(dir.path(), "", "").is_err());
    assert_eq!(devices().len(), 2);
    assert_eq!(pushes(), ["my-phone", "my-tablet"]);

    assert_eq!(
        pairing::disconnect_in(dir.path(), "my-phone", "My-Phone"),
        Ok(true)
    );
    assert_eq!(
        devices()
            .iter()
            .map(|d| d.device.as_str())
            .collect::<Vec<_>>(),
        ["my-tablet"]
    );
    assert_eq!(pushes(), ["my-tablet"]);
    assert!(guard::paired(&devices(), "my-phone", Some(&cookie("mine"))).is_err());
    assert!(guard::paired(&devices(), "my-tablet", Some(&cookie("theirs"))).is_ok());
}

/// Disconnect this phone in the drawer's ⋯ (assets/phone/app.js), run in
/// Node over a page made of plain objects: the header names the computer,
/// the menu asks first with No at the left and Disconnect lit at the right,
/// No sends nothing, Disconnect sends the phone's own name and leaves the
/// pairing screen waiting for a tap, as does the app opened again; skipped
/// without Node.
#[test]
fn disconnect_this_phone_asks_first_and_names_the_phone_itself() {
    let script = [PRELUDE, COMPUTER].concat()
        + r#"vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
const sent = [];
computer.route = (path, opts) => {
  if (opts && opts.method === "POST") { sent.push(path + " " + opts.body); return Promise.resolve({ ok: true, status: 200, json: async () => ({ said: "Disconnected from work" }) }); }
  return new Promise(() => {});
};
vm.runInContext(`
  state.me = { paired: true, computer: "work", device: "my-phone" };
  state.tabs = [];
  render();
`, ctx);
const button = (root, label) => root.all((x) => x.tag === "button" && (x.text === label || x.attrs["aria-label"] === label))[0];
const out = [];
(async () => {
  out.push("header=" + app.all((x) => x.className === "where computer").map((x) => x.text).join());
  button(app, "This phone's menu").fire("click");
  out.push("menu=" + body.all((x) => x.attrs.role === "menuitem").map((x) => x.text).join());
  button(body, "Disconnect this phone").fire("click");
  out.push("asks=" + body.text.includes("Disconnect this phone from work? [Y/n]"));
  const answers = body.all((x) => x.className === "answers")[0].kids.map((k) => k.text + (k.className.includes("lit") ? "*" : ""));
  out.push("answers=" + answers.join(","));
  button(body, "No").fire("click");
  out.push("no=" + sent.length + " menu=" + vm.runInContext("state.menu", ctx));
  button(app, "This phone's menu").fire("click");
  button(body, "Disconnect this phone").fire("click");
  button(body, "Disconnect").fire("click");
  await new Promise((r) => setImmediate(r));
  out.push("sent=" + sent.join(","));
  out.push("screen=" + app.text);
  // Opened again, its cookie no longer counting: the same screen, nothing asked.
  computer.route = (path, opts) => {
    if (opts && opts.method === "POST") { sent.push(path); return new Promise(() => {}); }
    if (path === "/api/me") return Promise.resolve({ ok: true, status: 200, json: async () => ({ paired: false, revoked: true, computer: "work", device: "my-phone" }) });
    return new Promise(() => {});
  };
  await vm.runInContext("start()", ctx);
  out.push("reopened=" + app.text + " sent=" + sent.length);
  console.log(out.join("\n"));
})();
"#;
    let Some(out) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "header=work",
            "menu=Disconnect this phone",
            "asks=true",
            "answers=No,Disconnect*",
            "no=0 menu=null",
            r#"sent=/api/disconnect {"device":"my-phone"}"#,
            "screen=This phone was disconnectedIt is no longer paired with work. Pair it again to carry on.Pair again",
            "reopened=This phone was unpairedIt is no longer paired with work. Pair it again to carry on.Pair again sent=1",
        ],
        "{out}"
    );
}

/// The drawer's ⋯ menu and a tab's (assets/phone/app.js), run in Node over a
/// page made of plain objects: both open just below the header, and one too
/// tall to fit there is left where app.css places it, clear of the status
/// bar; skipped without Node.
#[test]
fn both_menus_open_below_the_header_where_they_fit() {
    let script = [PRELUDE, COMPUTER].concat()
        + r#"vm.runInContext(fs.readFileSync(process.argv[1], "utf8"), ctx);
Object.defineProperty(Node.prototype, "offsetHeight", { get() { return 44 * this.kids.length; } });
app.querySelector = (q) => (q.endsWith(" .head") ? { getBoundingClientRect: () => ({ top: 59, bottom: 111 }) } : null);
vm.runInContext(`state.me = { paired: true, computer: "work" }; listen();`, ctx);
tell([{ index: 4, pane: "%4", name: "full titles", state: "done", needs: true, stage: "needs", group: "Needs you", group_tone: "needs", mark: "✓", tone: "passed", words: "finished" }]);
computer.answer = () => ({ type: "offers", offers: [] });
const tops = () => {
  const top = (open) => {
    vm.runInContext(open, ctx);
    const box = body.all((x) => x.attrs.role === "menu").at(-1);
    vm.runInContext("closeMenu()", ctx);
    return box.className + " " + (box.style.top || "app.css");
  };
  return top("phoneMenu()") + ", " + top("openMenu('4')");
};
console.log("upright=" + tops());
ctx.window.innerHeight = 150;
console.log("short=" + tops());
"#;
    let Some(out) = run_app_js(&script) else {
        return;
    };
    assert_eq!(
        out.lines().collect::<Vec<_>>(),
        [
            "upright=box menu 115px, box menu 115px",
            "short=box menu app.css, box menu app.css",
        ],
        "{out}"
    );
}

/// `claude-screen` and `claude-keys`, which the phone's screen view asks:
/// the screen is the Claude pane as drawn, in its colors with the cursor,
/// at its own size, which reading it leaves alone; keys go by name, a word
/// naming none refused, and `-l` types text as it is, logged without what
/// was typed; both refused for a pane not running Claude and with
/// Settings' `phone_screen` off.
#[test]
fn the_phone_reads_a_claude_panes_screen_and_presses_keys_in_it() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = claude_pane(&server);
    let size = |server: &TestServer| {
        let p = server.list()["sessions"][0]["tabs"][0]["panes"][0].clone();
        (p["cols"].clone(), p["rows"].clone())
    };
    let before = size(&server);
    server.ok(&[
        "send-keys",
        "-t",
        &pane,
        "-l",
        &format!(r"{CLEAR}; printf '\033[31mred words\033[0m\n'; {LISTEN}"),
    ]);
    server.ok(&["send-keys", "-t", &pane, "Enter"]);
    // Printed on a line of their own, not only in the command typed.
    wait_until(&server, "the red words shown", || {
        screen(&server, &pane)
            .lines()
            .any(|l| l.trim() == "red words")
    });
    let read: Value = serde_json::from_str(&server.ok(&["claude-screen", "-t", &pane])).unwrap();
    assert_eq!((read["cols"].clone(), read["rows"].clone()), before);
    let red = read["lines"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|l| l.as_array().unwrap())
        .find(|r| r[0] == "red words")
        .unwrap_or_else(|| panic!("{read}"))
        .clone();
    assert!(red[1].is_string(), "in its color: {red}");
    assert!(read["cursor"].is_array(), "{read}");
    assert_eq!(size(&server), before, "the pane's size left alone");

    server.ok(&[
        "claude-keys",
        "-t",
        &pane,
        "-s",
        "phone",
        "-l",
        "--",
        "secret words",
    ]);
    server.ok(&["claude-keys", "-t", &pane, "-s", "phone", "--", "Enter"]);
    wait_until(&server, "the words typed", || {
        screen(&server, &pane).contains("secret words")
    });
    let (code, _, err) = server.run(&["claude-keys", "-t", &pane, "--", "Upp"]);
    assert_eq!(code, 1);
    assert!(err.contains("isn't a key's name"), "{err}");
    // A press handed over after its asker gave up is refused.
    let (code, _, err) = server.run(&["claude-keys", "-t", &pane, "-u", "1", "--", "Up"]);
    assert_eq!(code, 1);
    assert!(err.contains("too late to press"), "{err}");
    let log = server.log();
    assert!(log.contains("): Pressed keys on its screen"), "{log}");
    assert!(
        !log.contains("secret words"),
        "what was typed stays out: {log}"
    );

    server.ok(&["new-tab", "-d", "-n", "plain"]);
    let plain = server.list()["sessions"][0]["tabs"][1]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    for args in [
        vec!["claude-screen", "-t", &plain],
        vec!["claude-keys", "-t", &plain, "Escape"],
    ] {
        let (code, _, err) = server.run(&args);
        assert_eq!(code, 1, "{args:?}");
        assert!(err.contains("isn't running in the pane"), "{args:?}: {err}");
    }

    common::write_settings(&server.home, json!({"phone_screen": false}));
    wait_until(&server, "the screen refused with the setting off", || {
        let (code, _, err) = server.run(&["claude-screen", "-t", &pane]);
        code == 1 && err.contains("off in Settings")
    });
    let (code, _, err) = server.run(&["claude-keys", "-t", &pane, "Escape"]);
    assert_eq!(code, 1);
    assert!(err.contains("off in Settings"), "{err}");
}

/// Text typed with Enter after it (`claude-keys -l -e`), as the screen
/// view's Send asks: a long message is submitted whole and once, and the
/// asker answered only after the Enter, so what it presses next lands after
/// it; a number with no menu showing is submitted; at a permission prompt a
/// number or words are typed alone, so its Yes isn't confirmed; and text refused leaves nothing typed nor entered.
#[test]
fn text_sent_from_the_phones_screen_is_submitted_but_at_a_menu() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let pane = claude_pane(&server);
    // Each line entered is printed again between brackets, so what was
    // submitted is told from what was only typed.
    let listen = r#"while read -r l; do printf "<%s>\n" "$l"; done"#;
    let shows = |what: &str| {
        let line = format!("{CLEAR}; printf '{what}\nready\n'; {listen}");
        server.ok(&["send-keys", "-t", &pane, "-l", &line]);
        server.ok(&["send-keys", "-t", &pane, "Enter"]);
        wait_until(&server, "the screen shown", || {
            screen(&server, &pane).lines().any(|l| l.trim() == "ready")
        });
    };
    let send = |text: &str| {
        server.ok(&[
            "claude-keys",
            "-t",
            &pane,
            "-s",
            "phone",
            "-l",
            "-e",
            "--",
            text,
        ]);
    };
    let entered = |text: &str| {
        let shown = screen(&server, &pane).replace('\n', "");
        shown.matches(&format!("<{text}>")).count()
    };

    shows("");
    let long = "how we looking ".repeat(30).trim().to_string();
    send(&long);
    // Pressed as soon as it is answered: on a line of its own.
    server.ok(&["claude-keys", "-t", &pane, "-l", "--", "next"]);
    wait_until(&server, "the message submitted", || entered(&long) == 1);
    server.ok(&["claude-keys", "-t", &pane, "--", "Enter"]);
    wait_until(&server, "the next words entered", || entered("next") == 1);
    assert_eq!(entered(&long), 1, "once");

    send("2");
    wait_until(&server, "a number submitted", || entered("2") == 1);

    let (code, _, err) = server.run(&[
        "claude-keys",
        "-t",
        &pane,
        "-u",
        "1",
        "-l",
        "-e",
        "--",
        "late",
    ]);
    assert_eq!(code, 1);
    assert!(err.contains("too late to press"), "{err}");
    let (code, _, err) = server.run(&["claude-keys", "-t", &pane, "-e", "--", "Up"]);
    assert_eq!(code, 1, "Enter follows only text");
    assert!(err.contains("-l"), "{err}");

    server.ok(&["claude-keys", "-t", &pane, "--", "C-c"]);
    show_prompt(&server, &pane);
    send("2");
    send("no");
    // Longer than the Enter would take to follow.
    std::thread::sleep(Duration::from_millis(600));
    let shown = screen(&server, &pane);
    let last = shown.lines().rfind(|l| !l.trim().is_empty()).unwrap();
    assert_eq!(last.trim(), "2no", "typed once, not entered: {shown}");
    assert!(!shown.contains("late"), "{shown}");
}

/// The screen view (assets/phone/app.js's `openScreen`), run in Node over a
/// page of its own: a tab waiting with no prompt the app can read offers
/// "Show the screen" in its channel and its ⋯ menu; the view draws the
/// screen in its colors with the cursor, its keys hidden until the keyboard
/// button shows them, its arrows press ↑, Ctrl lit then `c` typed presses
/// Ctrl-C and puts Ctrl out, as hiding the keys does, the keys stay as they
/// are pressed and the end of the screen stays in view as they show and hide
/// when it was, Send and the keyboard's return key each send the field's
/// words to be typed and submitted, an empty field nothing, and ‹ closes it and stops reading; with Settings'
/// `phone_screen` off neither the button nor the option shows; skipped
/// without Node.
#[test]
fn a_tab_waiting_on_what_the_app_cant_read_offers_its_screen_and_its_keys() {
    let script = [CHANNEL_PAGE, COMPUTER, LOADED, r##"
Node.prototype.getBoundingClientRect = () => ({ top: 0, bottom: 0, left: 0, width: 0, height: 0 });
document.body = new Node("body");
document.removeEventListener = () => {};
const posted = [];
let reads = 0;
computer.route = (path, opts) => {
  // Each press says when the phone gives it up, left out of what is shown.
  if (opts && opts.method === "POST") {
    const { until, ...rest } = JSON.parse(opts.body);
    if (typeof until !== "number") throw new Error("a press without its deadline");
    posted.push(path + " " + JSON.stringify(rest));
  }
  else if (path.endsWith("/screen")) reads++;
  const screen = { cols: 10, rows: 2, cursor: [2, 1], lines: [[["hi", "#ff0000", null, 1]], [["ab", null, null, 0]]] };
  return Promise.resolve({ ok: true, status: 200, json: async () => (path.endsWith("/screen") ? screen : {}) });
};
const tab = { pane: "%5", index: 2, name: "phone", state: "waiting", wait: "a form", prompt: null, unread: true, turn: { prompt: "go" } };
vm.runInContext(`state.me = { paired: true, computer: "mac" }; listen(); state.open = "5";`, ctx);
const update = (screen) => tell([tab], { screen });
const button = (label) => document.body.all().concat(app.all()).find((x) => x.tagName === "button" && x.textContent === label);
const tick = async () => { for (let i = 0; i < 5; i++) await new Promise((r) => setImmediate(r)); };
const out = [];
(async () => {
  // Waiting with nothing unread on its screen (a permission approved, its
  // command running): no card.
  tell([{ ...tab, unread: false }], { screen: true });
  out.push("read card=" + !!app.querySelector(".card"));
  update(true);
  out.push("card=" + app.querySelector(".card").textContent);
  app.querySelector(".head button.tab-menu").click();
  out.push("menu=" + !!button("Show the screen"));
  button("Show the screen").click();
  await tick();
  const view = document.body.querySelector(".term-screen");
  out.push("open=" + !!view + " reads=" + reads);
  const rows = view.querySelectorAll(".term .term-row");
  out.push("rows=" + rows.length + " first=" + rows[0].textContent + " " + JSON.stringify(rows[0].children[0].style) + " " + rows[0].children[0].className);
  out.push("cursor=" + rows[1].children.map((c) => c.textContent + ":" + JSON.stringify(c.style)).join("|"));
  const keys = view.querySelector(".keys");
  const keysButton = view.querySelector("button.keys-button");
  const pan = view.querySelector(".term-pan");
  const looks = () => [keys.hidden ? "hidden" : "shown", keysButton["aria-label"], keysButton["aria-expanded"], keysButton.classList.has("lit")].join(",");
  out.push("keys=" + looks());
  pan.scrollTop = 900;
  keysButton.click();
  out.push("keys=" + looks() + " kept at end=" + (pan.scrollTop >= 900));
  out.push("rows=" + keys.children.map((r) => r.children.map((k) => k.textContent).join(" ")).join(" / "));
  pan.scrollTop = 300;
  const ctrl = button("Ctrl");
  ctrl.click();
  keysButton.click();
  out.push("keys=" + looks() + " ctrl=" + ctrl.classList.has("lit") + " scroll=" + pan.scrollTop);
  keysButton.click();
  button("↑").click();
  await tick();
  ctrl.click();
  out.push("lit=" + ctrl.classList.has("lit"));
  const field = view.querySelector("input");
  field.value = "c";
  field.dispatchEvent(new Event("input", { data: "c" }));
  await tick();
  out.push("after=" + ctrl.classList.has("lit") + " field=" + JSON.stringify(field.value));
  field.value = "2";
  view.querySelector("button.send").click();
  await tick();
  out.push("posted=" + posted.splice(0).join(" | "));
  field.value = "how we looking";
  field.dispatchEvent(Object.assign(new Event("keydown", { key: "Enter" }), { preventDefault() {} }));
  view.querySelector("button.send").click();
  await tick();
  out.push("return=" + posted.join(" | ") + " field=" + JSON.stringify(field.value));
  // Two messages that fail together come back apart.
  const answers = computer.route;
  computer.route = (path, opts) => (opts && opts.method === "POST" ? Promise.resolve({ ok: false, status: 409, text: async () => "no", json: async () => ({ error: "no" }) }) : answers(path, opts));
  for (const text of ["run the tests", "then push"]) {
    field.value = text;
    view.querySelector("button.send").click();
  }
  await tick();
  out.push("back=" + JSON.stringify(field.value));
  field.value = "";
  computer.route = answers;
  out.push("after keys=" + looks());
  button("‹").click();
  out.push("closed=" + !document.body.querySelector(".term-screen"));
  button("Show the screen").click();
  out.push("again hidden=" + document.body.querySelector(".term-screen .keys").hidden);
  button("‹").click();
  update(false);
  out.push("off card=" + !button("Show the screen"));
  app.querySelector(".head button.tab-menu").click();
  out.push("off menu=" + !button("Show the screen"));
  console.log(out.join("\n"));
  process.exit(0);
})();
"##]
    .concat();
    let Some(stdout) = run_app_js(&script) else {
        return;
    };
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(
        lines,
        [
            "read card=false",
            "card=● Waiting on youClaude shows something the phone can't read hereShow the screen",
            "menu=true",
            "open=true reads=1",
            r##"rows=2 first=hi {"color":"#ff0000"} t-b"##,
            r##"cursor=ab:{}| :{"color":"var(--term-bg)","background":"var(--term-fg)"}"##,
            "keys=hidden,Show the keys,false,false",
            "keys=shown,Hide the keys,true,true kept at end=true",
            "rows=Esc Ctrl Tab ⇧Tab / ← ↑ ↓ → Enter",
            "keys=hidden,Show the keys,false,false ctrl=false scroll=300",
            "lit=true",
            "after=false field=\"\"",
            r#"posted=/api/tabs/5/keys {"keys":["Up"]} | /api/tabs/5/keys {"keys":["C-c"]} | /api/tabs/5/keys {"text":"2","enter":true}"#,
            r#"return=/api/tabs/5/keys {"text":"how we looking","enter":true} field="""#,
            r#"back="run the tests then push""#,
            "after keys=shown,Hide the keys,true,true",
            "closed=true",
            "again hidden=true",
            "off card=true",
            "off menu=true",
        ],
        "{stdout}"
    );
}

//! `switchboard notify` (src/cmd/notify.rs): the text in your Slack app's
//! DM with its bot token and owner stored (exit 0), else pushed to a paired
//! phone while Settings' `phone` is on (exit 0), else in Notifications
//! (exit 1).

use std::io::Write;
use std::process::{Output, Stdio};
use std::time::{Duration, Instant};

use crate::common::{self, TestServer, http::SlackApp};

fn said(out: &Output, code: i32) -> String {
    assert_eq!(
        out.status.code(),
        Some(code),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

#[test]
fn with_the_bot_token_and_owner_it_posts_in_the_owners_dm() {
    let server = TestServer::start();
    let slack = SlackApp::new(&server.home);
    let out = server
        .binary(&["notify", "hello", "there"])
        .envs(slack.env())
        .output()
        .unwrap();
    assert_eq!(said(&out, 0), "Sent to your Slack app's DM.");
    let kept = std::fs::read_to_string(server.state.join("slack-app.json")).unwrap();
    assert!(
        kept.contains(SlackApp::DM),
        "the DM kept for the Slack view: {kept}"
    );
    assert_eq!(
        slack.posted(),
        [(SlackApp::DM.to_string(), "hello there".to_string())]
    );
    let opened = slack
        .fake
        .seen()
        .into_iter()
        .find(|r| r.path() == "/api/conversations.open")
        .expect("the DM opened");
    assert_eq!(opened.text(), format!("users={}", SlackApp::OWNER));

    // Its words from stdin, with who sent them above.
    let mut child = server
        .binary(&["notify", "--from", "oncall"])
        .envs(slack.env())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"db is down\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(said(&out, 0), "Sent to your Slack app's DM.");
    assert_eq!(slack.posted()[1].1, "*oncall*\ndb is down");
}

#[cfg(feature = "phone")]
#[test]
fn without_the_bot_token_it_pushes_to_a_paired_phone() {
    use common::http::{Fake, Reply, Service};
    let server = TestServer::start();
    if switchboard::platform::NAME == "macOS" {
        common::stand_in::security(&server.home.join("bin"), &server.home.join("keychain"));
    }
    let push = Fake::start(Service::Web, |req| match req.path() {
        "/phone" => Some(Reply::bytes(201, "text/plain", "")),
        _ => None,
    });
    let config = server.home.join(".config/switchboard");
    std::fs::create_dir_all(&config).unwrap();
    std::fs::write(
        config.join("phone.json"),
        serde_json::json!({"owner": "me@example.com", "devices": ["phone"]}).to_string(),
    )
    .unwrap();
    let dir = server.state.join("phone");
    std::fs::create_dir_all(&dir).unwrap();
    // RFC 8291's example browser key and secret.
    std::fs::write(
        dir.join("push.json"),
        serde_json::json!([{
            "device": "phone",
            "endpoint": format!("{}/phone", push.url),
            "p256dh": "BCVxsr7N_eNgVRqvHtD0zTZsEc6-VV-JvLexhqUzORcxaOzi6-AYWXvTBHm4bjyPjs7Vd8pZGH6SRpkNtoIAiw4",
            "auth": "BTBZMqHH6r4Tts7J_aSIgg",
        }])
        .to_string(),
    )
    .unwrap();
    // With Settings' `phone` off, nothing is pushed.
    let out = server.binary(&["notify", "hello"]).output().unwrap();
    assert_eq!(said(&out, 1), "Added to Notifications.");
    assert!(push.seen().is_empty());

    common::write_settings(&server.home, serde_json::json!({ "phone": true }));
    let out = server.binary(&["notify", "hello"]).output().unwrap();
    assert_eq!(said(&out, 0), "Pushed to your phone.");
    let paths: Vec<String> = push.seen().iter().map(|r| r.path().to_string()).collect();
    assert_eq!(paths, ["/phone"]);
}

#[test]
fn with_neither_it_adds_a_notification() {
    let server = TestServer::start();
    let out = server
        .binary(&["notify", "the deploy finished"])
        .output()
        .unwrap();
    assert_eq!(said(&out, 1), "Added to Notifications.");
    let history = server.state.join("notifications");
    let kept = || {
        std::fs::read_dir(&history)
            .into_iter()
            .flatten()
            .flatten()
            .map(|f| std::fs::read_to_string(f.path()).unwrap_or_default())
            .any(|t| t.contains("the deploy finished") && t.contains("\"notify\""))
    };
    let deadline = common::deadline(Duration::from_secs(10));
    while !kept() {
        assert!(Instant::now() < deadline, "the notification kept");
        std::thread::sleep(Duration::from_millis(50));
    }

    let (code, _, err) = server.run_binary(&["notify", "  "]);
    assert_eq!(code, 2, "{err}");
}

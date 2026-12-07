//! The behavior map: `switchboard behavior-map event` refusing what isn't
//! an event, the view opened beside the pane following the history as
//! events arrive, and Settings' `behavior_map` taking it away.

use std::io::Write;
use std::path::Path;
use std::process::Stdio;

use crate::common::TestServer;
use switchboard::behavior_map::history;

fn event(nodes: &[(&str, &str)]) -> String {
    let nodes: Vec<_> = nodes
        .iter()
        .map(|(id, status)| serde_json::json!({"id": id, "label": format!("Behavior {id}"), "status": status}))
        .collect();
    serde_json::json!({
        "kind": "added",
        "summary": "Found a behavior",
        "affected": [],
        "map": {
            "outcome": "Import keeps every record",
            "nodes": nodes,
            "edges": [],
            "groups": [],
            "current": "B1",
            "state": "active",
        }
    })
    .to_string()
}

fn record(server: &TestServer, dir: &Path, text: &str) -> (i32, String) {
    let mut child = server
        .binary(&["behavior-map", "event"])
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("switchboard runs");
    child
        .stdin
        .take()
        .unwrap()
        .write_all(text.as_bytes())
        .unwrap();
    let out = child.wait_with_output().unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn event_refuses_a_line_that_is_no_event_and_leaves_the_history() {
    let server = TestServer::start();
    let task = server.dir.path().join("task");
    std::fs::create_dir_all(&task).unwrap();
    assert_eq!(record(&server, &task, &event(&[("B1", "untested")])).0, 0);
    let file = task.join(".behaviour-map/history.jsonl");
    let before = std::fs::read_to_string(&file).unwrap();

    let (code, said) = record(&server, &task, "{\"kind\": \"added\"}");
    assert_ne!(code, 0);
    assert!(said.contains("not an event"), "{said}");
    let (code, said) = record(&server, &task, &event(&[("B 1", "red")]));
    assert_ne!(code, 0);
    assert!(said.contains("isn't 1 to 32"), "{said}");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), before);

    // Only below the folder it runs in.
    let out = server
        .binary(&["behavior-map", "event", "/"])
        .current_dir(&task)
        .output()
        .unwrap();
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("isn't in the current folder"));
    let out = server
        .binary(&["behavior-map", "event", "../escape"])
        .current_dir(&task)
        .output()
        .unwrap();
    assert!(
        !out.status.success(),
        "a folder made past .. is refused too"
    );
    assert!(!server.dir.path().join("escape").exists());
    // The event as an argument.
    let out = server
        .binary(&[
            "behavior-map",
            "event",
            "--json",
            &event(&[("B1", "green")]),
        ])
        .current_dir(&task)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("Recorded event 2"));

    let (_, out, _) = server.run_binary(&["behavior-map", "path", &task.to_string_lossy()]);
    assert_eq!(out.trim(), file.canonicalize().unwrap().to_string_lossy());
}

#[test]
fn the_view_beside_the_pane_follows_the_history_as_events_arrive() {
    let server = TestServer::start_with_settings(r#"{"behavior_map": true}"#);
    let task = server.dir.path().join("task");
    std::fs::create_dir_all(&task).unwrap();
    assert_eq!(record(&server, &task, &event(&[("B1", "red")])).0, 0);

    let mut client = server.attach(160, 40);
    client.wait_text("$");
    client.type_text(&format!("cd {} && echo in''-task\r", task.display()));
    client.wait_text("in-task");
    server.ok(&["press", "behavior-map"]);
    client.wait_text("Outcome: Import keeps every record");
    let shown = client.wait_text("Behavior B1");
    assert!(
        server.list().to_string().contains("@behavior_map"),
        "marked: {}",
        shown.join("\n")
    );

    // Appended while it is open: drawn with no key pressed.
    let file = history::folder(&task, None).join(history::HISTORY);
    let e = history::parse(&event(&[("B1", "red"), ("B2", "discovery")])).unwrap();
    history::append(&file, e, 0).unwrap();
    client.wait_for("the new behavior", |s| {
        s.iter()
            .any(|l| l.contains("B2") && l.contains("discovery") && l.contains("new"))
    });
}

#[test]
fn with_the_setting_off_show_says_so_and_the_palette_has_no_command() {
    let server = TestServer::start_with_settings(r#"{"behavior_map": false}"#);
    let (code, _, err) = server.run_binary(&["behavior-map", "show"]);
    assert_ne!(code, 0);
    assert!(err.contains("behavior map is off"), "{err}");
    let (code, _, err) = server.run(&["behavior-map-show"]);
    assert_ne!(code, 0);
    assert!(err.contains("behavior map is off"), "{err}");

    let mut client = server.attach(120, 30);
    client.wait_text("$");
    server.ok(&["press", "palette"]);
    client.type_text("behavior map");
    let screen = client.wait_text("behavior map");
    assert!(
        !screen
            .iter()
            .any(|l| l.contains("Show this tab's behavior map")),
        "{}",
        screen.join("\n")
    );
}

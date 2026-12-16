//! The behavior map: `switchboard behavior-map event` refusing what isn't
//! an event, the view opened beside the pane following the history as
//! events arrive, M-m and its places in the top bar and the side panel, and
//! Settings' `behavior_map` taking it all away.

use std::io::Write;
use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use crate::common::{TestClient, TestServer};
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

/// How long a look at the tabs may take to show: every 10 seconds, on a
/// tick of 2.
const A_LOOK: Duration = Duration::from_secs(25);

/// A task's folder under the test's home with one event recorded.
fn task(server: &TestServer, name: &str) -> std::path::PathBuf {
    let task = server.dir.path().join(name);
    std::fs::create_dir_all(&task).unwrap();
    assert_eq!(record(server, &task, &event(&[("B1", "red")])).0, 0);
    task
}

/// The client's shell in `dir`.
fn go(client: &mut TestClient, dir: &Path, said: &str) {
    let (first, rest) = said.split_at(1);
    client.type_text(&format!("cd {} && echo {first}''{rest}\r", dir.display()));
    client.wait_text(said);
}

/// Where `text` is on the screen, as (column, row) from 1.
fn cell_of(screen: &[String], text: &str) -> Option<(usize, usize)> {
    screen.iter().enumerate().find_map(|(y, row)| {
        let at = row.find(text)?;
        Some((row[..at].chars().count() + 1, y + 1))
    })
}

fn click(client: &mut TestClient, (col, row): (usize, usize)) {
    client.send(format!("\x1b[<0;{col};{row}M\x1b[<0;{col};{row}m").as_bytes());
}

fn map_open(server: &TestServer) -> bool {
    server.list().to_string().contains("@behavior_map_dir")
}

fn header_has_map(screen: &[String]) -> bool {
    screen
        .iter()
        .any(|l| l.contains("M-h") && l.contains("Map"))
}

#[test]
fn the_top_bar_shows_the_maps_key_once_there_is_one_and_it_opens_and_closes_the_map() {
    let server = TestServer::start_with_settings(r#"{"behavior_map": true}"#);
    let mut client = server.attach(200, 40);
    client.wait_text("$");
    let dir = server.dir.path().join("task");
    std::fs::create_dir_all(&dir).unwrap();
    go(&mut client, &dir, "in-task");
    let screen = client.wait_text("History");
    assert!(!header_has_map(&screen), "{}", screen.join("\n"));
    // Claude's first event shows it with no key pressed.
    task(&server, "task");
    let screen = client.wait_for_within("the key in the top bar", A_LOOK, header_has_map);
    let row = screen.iter().find(|l| l.contains("M-h")).unwrap();
    assert!(
        row.find("Note") < row.find("History") && row.find("History") < row.find("Map"),
        "{row}"
    );

    // Lit, its key and label one pill, as soon as the map opens.
    let lit = |s: &[String]| cell_of(s, "M-m Map").is_some();
    assert!(!lit(&screen), "{row}");
    client.send(b"\x1bm");
    client.wait_for("the map, its key lit", |s| {
        lit(s) && cell_of(s, "Outcome: Import keeps every record").is_some()
    });
    assert!(map_open(&server));
    client.send(b"\x1bm");
    client.wait_for("the map closed, its key no longer lit", |s| {
        !map_open(&server) && header_has_map(s) && !lit(s)
    });

    // A click on it is the key.
    let screen = client.wait_for("the top bar", header_has_map);
    let at = cell_of(&screen, "Map").unwrap();
    click(&mut client, at);
    let screen = client.wait_text("Outcome: Import keeps every record");
    click(&mut client, cell_of(&screen, "Map").unwrap());
    client.wait_for("the map closed", |_| !map_open(&server));

    // The palette's command only opens.
    server.ok(&["press", "behavior-map"]);
    client.wait_text("Outcome: Import keeps every record");
    server.ok(&["press", "behavior-map"]);
    assert!(map_open(&server));
}

#[test]
fn m_m_closes_the_map_from_either_pane_and_the_side_panel_lists_it() {
    let server =
        TestServer::start_with_settings(r#"{"behavior_map": true, "lone_pane_width": "165"}"#);
    let dir = task(&server, "task");
    let mut client = server.attach(365, 40);
    client.wait_text("$");
    let screen = client.wait_text("Read a link");
    assert!(cell_of(&screen, "Behavior map").is_none());
    go(&mut client, &dir, "in-task");
    let screen = client.wait_for_within("the side panel's row", A_LOOK, |s| {
        cell_of(s, "Behavior map").is_some()
    });
    let (_, row) = cell_of(&screen, "Behavior map").unwrap();
    assert!(screen[row - 1].contains("M-m"), "{}", screen[row - 1]);

    // Its click opens the map beside the pane, the map given the keys.
    click(&mut client, cell_of(&screen, "Behavior map").unwrap());
    client.wait_text("Outcome: Import keeps every record");
    let panes = || server.list()["sessions"][0]["tabs"][0]["panes"].clone();
    assert_eq!(panes().as_array().unwrap().len(), 2, "beside the pane");
    // From the map's pane, then from the tab's own.
    client.send(b"\x1bm");
    client.wait_for("closed from its own pane", |_| !map_open(&server));
    client.send(b"\x1bm");
    client.wait_text("Outcome: Import keeps every record");
    client.send(b"\x1b[1;3D");
    client.type_text("echo he''re\r");
    client.wait_text("here");
    client.send(b"\x1bm");
    client.wait_for("closed from the pane beside it", |s| {
        !map_open(&server) && cell_of(s, "Behavior map").is_some()
    });
}

#[test]
fn m_m_closes_a_map_open_for_another_folder() {
    let server = TestServer::start_with_settings(r#"{"behavior_map": true}"#);
    let dir = task(&server, "task");
    let other = server.dir.path().join("other");
    std::fs::create_dir_all(&other).unwrap();
    let mut client = server.attach(200, 40);
    client.wait_text("$");
    go(&mut client, &dir, "in-task");
    client.send(b"\x1bL");
    client.wait_for("two panes", |_| {
        server.list()["sessions"][0]["tabs"][0]["panes"]
            .as_array()
            .unwrap()
            .len()
            == 2
    });
    server.ok(&["press", "behavior-map"]);
    client.wait_text("Outcome: Import keeps every record");
    client.send(b"\x1b[1;3D");
    go(&mut client, &other, "in-other");
    let screen = client.wait_text("in-other");
    assert!(
        header_has_map(&screen),
        "an open map shows the key in a pane with none: {}",
        screen.join("\n")
    );
    client.send(b"\x1bm");
    client.wait_for("the map closed", |_| !map_open(&server));
}

#[test]
fn m_m_leaves_the_tab_when_the_pane_beside_the_map_has_ended() {
    let server =
        TestServer::start_with_settings(r#"{"behavior_map": true, "lone_pane_width": "165"}"#);
    let dir = task(&server, "task");
    let mut client = server.attach(365, 40);
    client.wait_text("$");
    go(&mut client, &dir, "in-task");
    client.send(b"\x1bm");
    client.wait_text("Outcome: Import keeps every record");
    let tab = || server.list()["sessions"][0]["tabs"][0].clone();
    let id = tab()["id"].clone();
    let shell = tab()["panes"][0]["id"].as_str().unwrap().to_string();
    server.ok(&["kill-pane", "-t", &shell]);
    client.wait_for("the map alone in the tab", |_| {
        tab()["panes"].as_array().unwrap().len() == 1 && map_open(&server)
    });
    client.send(b"\x1bm");
    client.wait_for("a shell in the map's place", |s| {
        !map_open(&server) && s.iter().any(|l| l.contains('$'))
    });
    assert_eq!(tab()["id"], id, "the tab stays");
}

#[test]
fn with_the_setting_off_m_m_only_says_so_and_nothing_shows_the_key() {
    let server =
        TestServer::start_with_settings(r#"{"behavior_map": false, "lone_pane_width": "165"}"#);
    let dir = task(&server, "task");
    let mut client = server.attach(365, 40);
    client.wait_text("$");
    go(&mut client, &dir, "in-task");
    let screen = client.wait_text("Read a link");
    assert!(!header_has_map(&screen) && cell_of(&screen, "Behavior map").is_none());
    client.send(b"\x1bm");
    client.wait_text("The behavior map is off");
    assert!(!map_open(&server));
}

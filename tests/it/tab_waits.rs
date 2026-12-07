//! A tab waiting on another (boards 205 to 207): set from a tab's menu, its
//! row under Waiting on a tab naming what it waits on, a loop refused,
//! dropped as the tabs it waits on close with one message for all it lets
//! go on, skipped by M-a, and kept through `restore-layout` pointing at the
//! same tab.

use crate::common;

use std::time::{Duration, Instant};

use common::{TestClient, TestServer};
use serde_json::Value;

const ALT: &str = "\x1b";

fn start() -> TestServer {
    TestServer::start_with_settings(r#"{"notifications": false, "tips": false}"#)
}

fn tabs(list: &Value) -> Vec<Value> {
    list["sessions"][0]["tabs"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

/// The tab named `name`.
fn tab(list: &Value, name: &str) -> Value {
    tabs(list)
        .into_iter()
        .find(|t| t["name"] == name)
        .unwrap_or(Value::Null)
}

fn stage(list: &Value, name: &str) -> String {
    tab(list, name)["stage"]["key"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn id(list: &Value, name: &str) -> String {
    tab(list, name)["id"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

fn index(list: &Value, name: &str) -> u64 {
    tab(list, name)["index"].as_u64().unwrap_or(0)
}

fn current(list: &Value) -> String {
    tabs(list)
        .into_iter()
        .find(|t| t["current"] == true)
        .and_then(|t| t["name"].as_str().map(str::to_string))
        .unwrap_or_default()
}

/// Waits until `list` satisfies `pred`.
fn wait_list(server: &TestServer, what: &str, pred: impl Fn(&Value) -> bool) -> Value {
    let deadline = common::deadline(Duration::from_secs(10));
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

/// A server with tabs named `names` after its first, and a client on it.
fn with_tabs(names: &[&str]) -> (TestServer, TestClient) {
    let server = start();
    let mut client = server.attach(140, 36);
    client.wait_text("$");
    for name in names {
        server.ok(&["new-tab", "-d", "-n", name]);
    }
    let n = names.len() + 1;
    wait_list(&server, "the tabs open", |l| tabs(l).len() == n);
    (server, client)
}

/// M-p's "Make this tab wait on another…" for the tab in front, then the
/// tab named by `option` in its picker.
fn wait_from_palette(client: &mut TestClient, title: &str, option: &str) {
    client.type_text(&format!("{ALT}p"));
    client.wait_text("Actions");
    client.type_text("Make this tab wait");
    client.wait_text("Make this tab wait on another…");
    client.type_text("\r");
    client.wait_text(title);
    client.type_text(&format!("/{option}"));
    client.wait_text("1/1");
    client.type_text("\r");
}

// Tab 2's menu in the sidebar offers "Wait on another tab…", whose picker
// lists tab 1; chosen, tab 2 is under Waiting on a tab, its row saying
// "after 1". Tab 1 waiting on tab 2 is then refused with a message.
#[test]
fn a_tab_set_to_wait_from_its_menu_is_under_waiting_and_a_loop_is_refused() {
    let (server, mut client) = with_tabs(&["second"]);
    let list = server.list();
    let first = tabs(&list)[0]["name"].as_str().unwrap().to_string();
    server.ok(&["select-tab", "-t", &id(&list, "second")]);
    wait_list(&server, "tab 2 in front", |l| current(l) == "second");
    client.type_text(&format!("{ALT}s"));
    wait_list(&server, "the sidebar focused", |l| {
        l["sessions"][0]["sidebar"]["focused"] == true
    });
    client.type_text("m");
    client.wait_text("Wait on another tab…");
    client.type_text("/Wait on");
    client.wait_for("the search narrowed", |s| {
        !s.iter().any(|l| l.contains("Rename it"))
    });
    client.type_text("\r");
    client.wait_text("Tab 2 waits on…");
    client.type_text("\r");
    wait_list(&server, "tab 2 under Waiting on a tab", |l| {
        stage(l, "second") == "waiting"
    });
    client.wait_text("WAITING ON A TAB");
    client.wait_text("after 1");

    client.type_text("\x1b");
    server.ok(&["select-tab", "-t", &id(&server.list(), &first)]);
    wait_list(&server, "tab 1 in front", |l| current(l) == first);
    wait_from_palette(&mut client, "Tab 1 waits on…", "second");
    client.wait_text("Tab 1 can't wait on tab 2: tab 2 already waits on tab 1.");
    let list = server.list();
    assert!(
        tab(&list, &first)["options"]["@tab_waits_on"].is_null(),
        "{list}"
    );
    assert_ne!(stage(&list, &first), "waiting");
}

// A tab waiting on two stays under Waiting on a tab once one of them
// closes, its row naming the other; once that closes too, both tabs that
// waited on it go on, named in one message.
#[test]
fn closing_the_tabs_waited_on_lets_the_waiting_ones_go_on_with_one_message() {
    let (server, mut client) = with_tabs(&["two", "three", "four"]);
    let list = server.list();
    let first = tabs(&list)[0]["name"].as_str().unwrap().to_string();
    let (one, two) = (id(&list, &first), id(&list, "two"));
    server.ok(&[
        "set",
        "-t",
        &id(&list, "three"),
        "@tab_waits_on",
        &format!("{one} {two}"),
    ]);
    server.ok(&["set", "-t", &id(&list, "four"), "@tab_waits_on", &one]);
    wait_list(&server, "both waiting", |l| {
        stage(l, "three") == "waiting" && stage(l, "four") == "waiting"
    });
    let (n1, n3, n4) = (
        index(&list, &first),
        index(&list, "three"),
        index(&list, "four"),
    );
    client.wait_text(&format!("after {n1}, {}", index(&list, "two")));

    server.ok(&["kill-tab", "-t", &two]);
    let list = wait_list(&server, "tab two closed", |l| tab(l, "two").is_null());
    assert_eq!(stage(&list, "three"), "waiting", "{list}");
    assert_eq!(
        tab(&list, "three")["options"]["@tab_waits_on"],
        one.as_str()
    );
    client.wait_text(&format!("after {n1}"));

    server.ok(&["kill-tab", "-t", &one]);
    wait_list(&server, "neither waiting", |l| {
        stage(l, "three") != "waiting"
            && stage(l, "four") != "waiting"
            && tab(l, "three")["options"]["@tab_waits_on"].is_null()
    });
    client.wait_text(&format!(
        "Tabs {n3} and {n4} no longer wait: tab {n1} closed."
    ));
}

// M-a stops at a flagged tab, but not at one that is flagged while it
// waits on another, which is under Waiting on a tab.
#[test]
fn m_a_skips_a_tab_waiting_on_another() {
    let (server, mut client) = with_tabs(&["waits", "flagged"]);
    let list = server.list();
    let first = tabs(&list)[0]["name"].as_str().unwrap().to_string();
    let (waits, flagged) = (id(&list, "waits"), id(&list, "flagged"));
    server.ok(&["set", "-t", &waits, "@pinned", "1"]);
    server.ok(&["set", "-t", &flagged, "@pinned", "1"]);
    server.ok(&["set", "-t", &waits, "@tab_waits_on", &id(&list, &first)]);
    wait_list(&server, "one waiting, one flagged", |l| {
        stage(l, "waits") == "waiting" && stage(l, "flagged") == "flagged"
    });
    client.type_text(&format!("{ALT}a"));
    wait_list(&server, "M-a at the flagged tab", |l| {
        current(l) == "flagged"
    });
    client.type_text(&format!("{ALT}a"));
    std::thread::sleep(Duration::from_millis(300) * common::patience());
    assert_ne!(current(&server.list()), "waits");
}

// `restore-layout` gives the tabs it brings back new IDs; what a tab waits
// on follows them, pointing at the same tab.
#[test]
fn restore_layout_keeps_a_dependency_on_the_same_tab() {
    let mut server = TestServer::start();
    let mut client = server.attach(80, 24);
    client.wait_text("$");
    drop(client);
    server.ok(&["new-tab", "-n", "two"]);
    server.ok(&["new-tab", "-n", "three"]);
    let list = server.list();
    server.ok(&[
        "set",
        "-t",
        &id(&list, "three"),
        "@tab_waits_on",
        &id(&list, "two"),
    ]);
    server.ok(&["save"]);
    common::write_settings(&server.home, serde_json::json!({ "auto_restore": false }));
    server.restart();
    let mut client = server.attach(80, 24);
    client.wait_text("$");
    server.ok(&["save"]);
    server.ok(&["save"]);
    server.ok(&["restore-layout"]);
    let list = wait_list(&server, "the tabs brought back", |l| {
        !tab(l, "three").is_null() && !tab(l, "two").is_null()
    });
    assert_eq!(
        tab(&list, "three")["options"]["@tab_waits_on"],
        id(&list, "two").as_str(),
        "{list}"
    );
    assert_eq!(stage(&list, "three"), "waiting");
}

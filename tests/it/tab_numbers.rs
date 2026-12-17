//! A tab's number moved and pinned, on a server of the test's own:
//! `switchboard tab-number` swaps two tabs' numbers, a closed pinned tab's
//! number is taken by no new tab and given back as the Reopen view reopens
//! it, matched by its Claude session, and unpinning it frees the number.

use crate::common;

use common::TestServer;

/// The tab's number and whether it is pinned, from its options.
fn number_of(server: &TestServer, tab: &str) -> (String, bool) {
    let n = server.ok(&["show", "-t", tab, "@tab_number"]);
    let pinned = server.ok(&["show", "-t", tab, "@tab_number_pinned"]);
    (n.trim().to_string(), pinned.trim() == "1")
}

fn new_tab(server: &TestServer, dir: &std::path::Path) -> String {
    let made = server.ok(&["new-tab", "-d", "-c", dir.to_str().unwrap()]);
    made.split_whitespace().next().unwrap_or("").to_string()
}

#[test]
fn moving_a_tab_onto_another_s_number_swaps_them_and_the_pin_goes_with_its_tab() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let a = new_tab(&server, &server.home);
    let b = new_tab(&server, &server.home);
    assert_eq!(number_of(&server, &a).0, "2");
    assert_eq!(number_of(&server, &b).0, "3");
    server.ok(&["tab-number", "-t", &b, "--pin"]);
    let said = server.ok(&["tab-number", "-t", &b, "2"]);
    assert_eq!(said.trim(), "Tab 3 is now tab 2; tab 2 is now tab 3");
    assert_eq!(
        number_of(&server, &b),
        ("2".into(), true),
        "the pin moved with it"
    );
    assert_eq!(number_of(&server, &a), ("3".into(), false));
    // A free number moves it there.
    server.ok(&["tab-number", "-t", &b, "4"]);
    assert_eq!(number_of(&server, &b), ("4".into(), true));
}

#[test]
fn a_closed_pinned_tab_keeps_its_number_until_reopened_or_unpinned() {
    let mut server = TestServer::start();
    let dir = server.home.join("planning");
    let scratch = server.home.join("scratch");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::create_dir_all(&scratch).unwrap();
    std::fs::create_dir_all(&server.state).unwrap();
    // A pinned tab closed at 2, logged as a closing tab logs it.
    let at = switchboard::util::now_ms() - 10_000;
    let closing = serde_json::json!({
        "at": at, "id": "@9", "index": 2, "name": "planning", "kind": "closed",
        "path": dir, "session": "s-7", "lived": 600_000, "panes": 1,
    });
    let shell = serde_json::json!({
        "at": at - 5_000, "id": "@8", "index": 5, "name": "scratch", "kind": "closed",
        "path": scratch, "lived": 600_000, "panes": 1,
    });
    std::fs::write(
        server.state.join("closed.jsonl"),
        format!("{shell}\n{closing}\n"),
    )
    .unwrap();
    let pins = server.state.join("pinned-tabs.json");
    let pin = serde_json::json!([
        { "number": 2, "session": "s-7", "name": "planning", "path": dir },
        { "number": 5, "name": "scratch", "path": scratch },
        { "number": 7, "session": "s-gone", "name": "gone", "path": dir },
    ]);
    std::fs::write(&pins, pin.to_string()).unwrap();
    server.restart();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    // A pin whose closing has left the log is let go once the tabs are
    // looked at.
    client.wait_for("the pin with no closing let go", |_| {
        !std::fs::read_to_string(&pins)
            .unwrap_or_default()
            .contains("s-gone")
    });
    let other = new_tab(&server, &server.home);
    assert_eq!(
        number_of(&server, &other).0,
        "3",
        "2 is kept for the pinned tab"
    );
    // Reopened by its session, it is tab 2 again, pinned.
    server.ok(&["press", "reopen-last-tab"]);
    client.wait_for("the pinned tab back at 2", |_| {
        let list = server.list();
        list["sessions"][0]["tabs"].as_array().is_some_and(|tabs| {
            tabs.iter().any(|t| {
                t["name"] == "planning"
                    && t["id"]
                        .as_str()
                        .is_some_and(|id| number_of(&server, id) == ("2".into(), true))
            })
        })
    });
    // Unpinning the closed one at 5 frees it for the next new tab.
    server.ok(&["tab-number", "--unpin", "5"]);
    let freed = std::fs::read_to_string(&pins).unwrap();
    assert_eq!(freed.trim(), "[]", "both pins let go: {freed}");
    let next = new_tab(&server, &server.home);
    assert_eq!(number_of(&server, &next).0, "4");
    let after = new_tab(&server, &server.home);
    assert_eq!(number_of(&server, &after).0, "5");
}

//! `switchboard view --beside <file>`: the file's view opened in the side
//! panel beside the caller's pane with the keys left there, a second call
//! for the same file leaving it be and one for another reading it there,
//! and the view following the file as it is rewritten.

use serde_json::Value;

use std::time::{Duration, Instant};

use crate::common::{self, TestServer};
use switchboard::mux::procinfo;

fn panes(list: &Value) -> Vec<Value> {
    list["sessions"][0]["tabs"][0]["panes"]
        .as_array()
        .unwrap()
        .clone()
}

#[test]
fn the_view_opens_beside_the_pane_once_and_follows_its_file() {
    let server = TestServer::start_with_settings(r#"{"lone_pane_width": "80"}"#);
    let mut client = server.attach(240, 40);
    client.wait_text("SIDE PANEL");
    let pane = panes(&server.list())[0]["id"].as_str().unwrap().to_string();
    let file = server.dir.path().join("issue.md");
    std::fs::write(&file, "# FEAT: First draft\n\nThe body as first drafted.\n").unwrap();

    let (code, _, err) = server.typed_in(&pane, &["view-beside", "issue.md"]);
    assert_eq!(code, 0, "{err}");
    client.wait_text("The body as first drafted.");
    let list = server.list();
    let shown = panes(&list);
    assert_eq!(shown.len(), 2, "{list}");
    let view = shown.iter().find(|p| p["id"] != pane.as_str()).unwrap();
    assert!(view.to_string().contains("@view_file"), "{list}");
    let view_id = view["id"].clone();
    // The keys stay in the caller's pane.
    assert!(
        shown
            .iter()
            .any(|p| p["id"] == pane.as_str() && p["active"] == true),
        "{list}"
    );
    client.type_text("echo typed''-here\r");
    client.wait_text("typed-here");

    // Again for the same file: the open view is left as it is.
    let (code, _, err) = server.typed_in(&pane, &["view-beside", "issue.md"]);
    assert_eq!(code, 0, "{err}");
    let again = panes(&server.list());
    assert_eq!(again.len(), 2);
    assert!(again.iter().any(|p| p["id"] == view_id));

    // Rewritten: the view shows the new text with nothing pressed.
    std::fs::write(
        &file,
        "# FEAT: First draft\n\nThe body as revised, with a new line.\n",
    )
    .unwrap();
    client.wait_text("The body as revised, with a new line.");

    // Another file: read in the same pane, which still counts as a view.
    let other = server.dir.path().join("ticket.md");
    std::fs::write(&other, "# Another draft\n\nThe other file.\n").unwrap();
    let (code, _, err) = server.typed_in(&pane, &["view-beside", "ticket.md"]);
    assert_eq!(code, 0, "{err}");
    client.wait_text("The other file.");
    let list = server.list();
    let after = panes(&list);
    assert_eq!(after.len(), 2, "{list}");
    let view = after.iter().find(|p| p["id"] == view_id).unwrap();
    assert!(view.to_string().contains("ticket.md"), "{list}");
}

#[test]
fn a_view_replaced_in_its_pane_leaves_the_next_one_its_mark_to_draw_pictures() {
    let server = TestServer::start_with_settings(r#"{"lone_pane_width": "80"}"#);
    let mut client = server.attach_as("xterm-kitty", 240, 40);
    client.wait_text("SIDE PANEL");
    let pane = panes(&server.list())[0]["id"].as_str().unwrap().to_string();
    let beside = || {
        panes(&server.list())
            .into_iter()
            .find(|p| p["id"] != pane.as_str())
            .expect("the view's pane")
    };
    let is_marked = || beside().to_string().contains("@allow_passthrough");
    let mut before = None;
    for n in 0..4 {
        let name = format!("page-{n}.md");
        let words = format!("The words of page {n}.");
        std::fs::write(
            server.dir.path().join(&name),
            format!("# Page {n}\n\n{words}\n"),
        )
        .unwrap();
        let (code, _, err) = server.typed_in(&pane, &["view-beside", &name]);
        assert_eq!(code, 0, "{err}");
        client.wait_text(&words);
        let pid = beside()["pid"].as_u64().unwrap() as u32;
        // The one before has ended, with whatever it does as it ends.
        let deadline = common::deadline(Duration::from_secs(5));
        while before.is_some_and(|old| procinfo::started_at(old).is_some()) {
            assert!(Instant::now() < deadline, "the view before still runs");
            std::thread::sleep(Duration::from_millis(20));
        }
        before = Some(pid);
        assert!(is_marked(), "page {n}: {}", beside());
    }
}

//! The health light (src/health.rs), against a server of the test's own:
//! a save that fails, and a Claude connector recorded as not connected,
//! each named on the sidebar's top line and in the box of what stopped
//! (from a click on the mark, M-p's action and Enter on its Tab stop), at
//! the right end of the tab header with the sidebar hidden, and gone once
//! it recovers; with `health_light` off, nothing. A lookup stuck and
//! GitHub's limit running low are in tests/it/sources.rs, with its stand-in
//! GitHub.

use crate::common;

use common::{TestClient, TestServer};
use serde_json::json;

/// The sidebar's part of the top line.
fn top(screen: &[String]) -> String {
    screen
        .first()
        .map(|l| l.chars().take(34).collect())
        .unwrap_or_default()
}

/// Waits for the mark's count on the sidebar's top line (`None`: no mark).
pub(crate) fn wait_mark(client: &mut TestClient, count: Option<usize>) {
    let want = count.map(|n| format!("● {n}"));
    client.wait_for(&format!("the health light at {want:?}"), |s| {
        let top = top(s);
        match &want {
            Some(mark) => top.trim_end().ends_with(mark.as_str()),
            None => !top.contains('●'),
        }
    });
}

/// Writes `connectors.json` with Fathom's last answer.
fn fathom(server: &TestServer, ok: bool) {
    std::fs::create_dir_all(&server.state).unwrap();
    let now = switchboard::util::now_ms();
    std::fs::write(
        server.state.join("connectors.json"),
        json!({ "Fathom": { "ok": ok, "at": now, "checked": now,
            "message": "Fathom isn't connected in Claude: run /mcp and sign in." } })
        .to_string(),
    )
    .unwrap();
}

/// Puts a folder with something in it where the file before each write is
/// kept (layout.json.1), so the next save fails, whatever a save before it
/// left there.
fn block(kept: &std::path::Path) {
    let _ = std::fs::remove_file(kept);
    std::fs::create_dir_all(kept.join("in-the-way")).unwrap();
}

fn with(more: serde_json::Value) -> serde_json::Value {
    let mut all = json!({ "notifications": false, "tips": false });
    for (k, v) in more.as_object().unwrap() {
        all[k] = v.clone();
    }
    all
}

/// A server with `more` settings from its start, so no reload of them
/// closes a box a test waits for.
fn start(more: serde_json::Value) -> TestServer {
    TestServer::start_with_settings(&with(more).to_string())
}

#[test]
fn a_save_that_fails_is_named_until_one_lands() {
    let server = start(json!({}));
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    server.ok(&["save"]);
    wait_mark(&mut client, None);
    server.ok(&["press", "health"]);
    client.wait_text("Nothing has stopped.");
    // The file before each write is kept as layout.json.1, which can't be
    // where a folder with something in it is.
    let blocked = server.state.join("layout.json.1");
    block(&blocked);
    let (code, _, err) = server.run(&["save"]);
    assert_ne!(code, 0, "the save failed: {err}");
    wait_mark(&mut client, Some(1));
    server.ok(&["press", "health"]);
    client.wait_text("● saves <1m old");
    client.wait_text("server.log");
    // Out of the way, the next save lands, and the box left open closes
    // itself as the mark goes.
    std::fs::remove_dir_all(&blocked).unwrap();
    server.ok(&["save"]);
    wait_mark(&mut client, None);
    client.wait_for("the box closed by itself", |s| {
        !s.join("\n").contains("server.log")
    });
}

#[test]
fn a_connector_down_is_named_on_the_sidebar_and_its_box_opens_by_click_palette_and_tab_stop() {
    let server = start(json!({}));
    fathom(&server, false);
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    wait_mark(&mut client, Some(1));

    // A click on the mark.
    let screen = client.screen();
    let col = top(&screen).chars().position(|c| c == '●').unwrap() + 1;
    client.send(format!("\x1b[<0;{col};1M\x1b[<0;{col};1m").as_bytes());
    client.wait_text("● Fathom not connected");
    client.wait_text("run /mcp and sign in");
    client.send(b"\x1b");
    client.wait_for("the box closed", |s| {
        !s.join("\n").contains("run /mcp and sign in")
    });

    // A right click on it opens the same box, as any item's menu.
    client.send(format!("\x1b[<2;{col};1M\x1b[<2;{col};1m").as_bytes());
    client.wait_text("● Fathom not connected");
    client.send(b"\x1b");
    client.wait_for("the box closed", |s| {
        !s.join("\n").contains("run /mcp and sign in")
    });

    // M-p's action, found in M-p.
    client.type_text("\x1bp");
    client.wait_text("› ");
    client.type_text("What stopped");
    client.wait_text("What stopped: the health light");
    client.type_text("\r");
    client.wait_text("run /mcp and sign in");
    // Esc goes back to M-p, and again closes it.
    client.send(b"\x1b");
    client.wait_text("─ Actions ");
    client.send(b"\x1b");
    client.wait_for("M-p closed", |s| !s.join("\n").contains("─ Actions "));

    // Its Tab stop, the sidebar's first, before the group's heading and
    // the tab: M-s, Shift-Tab twice, Enter.
    client.send(b"\x1bs");
    client.send(b"\x1b[Z\x1b[Z");
    client.wait_for("the mark named under the cursor", |s| {
        top(s).contains("● Fathom not conn")
    });
    client.send(b"\r");
    client.wait_text("run /mcp and sign in");
    client.send(b"\x1b");
    client.wait_for("the box closed", |s| {
        !s.join("\n").contains("run /mcp and sign in")
    });

    // Connected again: gone, the cursor still on the mark going back to the
    // tab in front.
    fathom(&server, true);
    wait_mark(&mut client, None);
    client.wait_for("the cursor back on the tab", |s| {
        s.iter().any(|l| l.starts_with("▌○ 1"))
    });
}

#[test]
fn with_the_sidebar_hidden_the_tab_header_names_what_stopped() {
    let server = start(json!({ "sidebar": false }));
    fathom(&server, false);
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    let screen = client.wait_for("the header's health light", |s| {
        s[0].trim_end().ends_with("● Fathom not connected")
    });
    let col = screen[0].trim_end().chars().count() - 2;
    client.send(format!("\x1b[<0;{col};1M\x1b[<0;{col};1m").as_bytes());
    client.wait_text("run /mcp and sign in");
    client.send(b"\x1b");
    client.wait_for("the box closed", |s| {
        !s.join("\n").contains("run /mcp and sign in")
    });
    // A right click on it opens the same box.
    client.send(format!("\x1b[<2;{col};1M\x1b[<2;{col};1m").as_bytes());
    client.wait_text("run /mcp and sign in");
    client.send(b"\x1b");
    fathom(&server, true);
    client.wait_for("the header's health light gone", |s| !s[0].contains('●'));
}

/// The macOS app is told what stopped, to name in its list of tabs.
#[test]
fn the_app_is_told_what_stopped() {
    let server = start(json!({}));
    let mut native = crate::native::NativeClient::attach(&server, 160, 30);
    native.wait_text("$");
    fathom(&server, false);
    let names = |c: &crate::native::NativeClient| c.look.as_ref().map(|l| l.stopped.clone());
    native.wait("Fathom named", |c| {
        names(c).is_some_and(|n| n == ["Fathom not connected"])
    });
    native.run("health");
    native.wait("the box of it", |c| {
        let mut shown = c.boxes.shown.iter();
        shown.any(|s| format!("{:?}", s.what).contains("● Fathom not connected"))
    });
    fathom(&server, true);
    native.wait("nothing named", |c| names(c).is_some_and(|n| n.is_empty()));
}

#[test]
fn with_the_health_light_off_nothing_is_named() {
    let server = start(json!({ "health_light": false }));
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    server.ok(&["press", "health"]);
    client.wait_text("The health light is off");
    client.send(b"\x1b");
    // A save failing and a connector down, named by nothing.
    server.ok(&["save"]);
    block(&server.state.join("layout.json.1"));
    assert_ne!(server.run(&["save"]).0, 0);
    fathom(&server, false);
    let deadline = common::deadline(std::time::Duration::from_secs(3));
    while std::time::Instant::now() < deadline {
        assert!(!top(&client.screen()).contains('●'), "nothing named");
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // On again, both are.
    common::write_settings(&server.home, with(json!({})));
    wait_mark(&mut client, Some(2));
}

//! The browser view: `browse-open` (`switchboard browse`) refusing any
//! address but https:// and this computer's http://, and Settings'
//! `browser_view` off making every way in say so and start nothing, M-k
//! in a tab with no Claude saying so, and the view's frames on their own
//! channel reaching a terminal as only what changed, and only while it has
//! the view's tab in front, the view told to stop drawing while none does.

use std::io::Write;

use switchboard::mux::proto::{self, ClientMsg, ServerMsg, ToView};
use switchboard::mux::terminal::Window;

use crate::common::{self, TestServer};

#[test]
fn a_view_s_frames_reach_a_kitty_terminal_as_only_what_changed() {
    let server = TestServer::start();
    // Not saying it is local, so the frames go inline rather than in
    // shared memory the test's client would never read.
    let mut client = server.attach_as("xterm-kitty", 100, 30);
    client.wait_text("$");
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let white = common::jpeg_of(64, |_, _| [255, 255, 255]);
    // A pane not allowed to send pictures has its frames dropped.
    let mut frames = common::open_frames(&server, &pane);
    common::send_frame(&mut frames, 7, 8, 4, &white);
    server.ok(&["set", "-t", &pane, "@allow_passthrough", "1"]);
    common::send_frame(&mut frames, 7, 8, 4, &white);
    let whole = b"a=T,U=1,f=24,s=64,v=64,q=2,i=7,c=8,r=4,o=z,t=d";
    client.wait_sent("the whole frame", whole);
    // The same page again sends nothing; a dot sends its square alone.
    common::send_frame(&mut frames, 7, 8, 4, &white);
    let dot = common::jpeg_of(64, |x, y| {
        if (40..44).contains(&x) && (40..44).contains(&y) {
            [0, 0, 0]
        } else {
            [255, 255, 255]
        }
    });
    common::send_frame(&mut frames, 7, 8, 4, &dot);
    client.wait_sent(
        "the dot's square",
        b"a=f,r=1,f=24,x=32,y=32,s=16,v=16,q=2,i=7,t=d",
    );
    let count =
        |raw: &[u8], needle: &[u8]| raw.windows(needle.len()).filter(|w| *w == needle).count();
    assert_eq!(count(&client.raw, b"a=T,"), 1, "one whole frame");
    assert_eq!(count(&client.raw, b"a=f,"), 1, "one square");
    // A terminal attaching later gets the newest frame whole; one showing
    // another session gets none.
    let mut later = server.attach_as("xterm-kitty", 100, 30);
    later.wait_sent("the newest frame", whole);
    let mut elsewhere = common::TestClient::attach_with(
        &server.socket(),
        Some("elsewhere"),
        100,
        30,
        None,
        "xterm-kitty",
    );
    elsewhere.wait_text("$");
    common::send_frame(&mut frames, 7, 8, 4, &white);
    later.wait_sent("the white page again", b"a=f,r=1,f=24,x=32,y=32");
    elsewhere.screen();
    assert!(
        !common::sent(&elsewhere.raw, b"a=T,"),
        "another session's terminal"
    );
    assert!(
        !common::sent(&elsewhere.raw, b"a=f,"),
        "another session's terminal"
    );
    // Its program replaced (another page opened in its place), the pane's
    // frames are deleted from the terminals and not sent again.
    server.ok(&["respawn-pane", "-k", "-t", &pane]);
    later.wait_sent("the frame deleted", b"a=d,d=I,i=7,q=2");
    let mut after = server.attach_as("xterm-kitty", 100, 30);
    after.wait_text("$");
    after.screen();
    assert!(
        !common::sent(&after.raw, b"i=7,"),
        "a replaced view's frame"
    );
}

#[test]
fn a_view_draws_only_while_a_terminal_has_its_tab_in_front() {
    let server = TestServer::start();
    let mut client = server.attach_as("xterm-kitty", 100, 30);
    client.wait_text("$");
    let mut elsewhere = common::TestClient::attach_with(
        &server.socket(),
        Some("elsewhere"),
        100,
        30,
        None,
        "xterm-kitty",
    );
    elsewhere.wait_text("$");
    let list = server.list();
    let first = |session: usize, what: &str| {
        let tab = &list["sessions"][session]["tabs"][0];
        let id = if what == "tab" {
            &tab["id"]
        } else {
            &tab["panes"][0]["id"]
        };
        id.as_str().map_or_else(|| id.to_string(), String::from)
    };
    let mut view = common::open_frames_saying(&server, &first(0, "pane"), Some(false));
    let mut other = common::open_frames_saying(&server, &first(1, "pane"), Some(false));
    // Each in front of its own terminal, both draw.
    assert_eq!(told(&mut view), Some(ToView::Wake));
    assert_eq!(told(&mut other), Some(ToView::Wake));
    server.ok(&["set", "-t", &first(0, "pane"), "@allow_passthrough", "1"]);
    let white = common::jpeg_of(64, |_, _| [255, 255, 255]);
    // Its window behind another, the terminal still shows the page.
    client.send(b"\x1b[O");
    common::send_frame(&mut view, 7, 8, 4, &white);
    client.wait_sent("the frame", b"a=T,U=1,f=24,s=64,v=64,q=2,i=7");
    // Another tab over it: told to stop, and a frame still on its way is
    // kept for when the terminal comes back.
    let session = list["sessions"][0]["name"].as_str().unwrap();
    server.ok(&["new-tab", "-s", session]);
    assert_eq!(told(&mut view), Some(ToView::Pause));
    let black = common::jpeg_of(64, |_, _| [0, 0, 0]);
    common::send_frame(&mut view, 7, 8, 4, &black);
    client.screen();
    assert!(!common::sent(&client.raw, b"a=f,"), "sent to a tab behind");
    // A view opening behind is told so at once, but not one from before it
    // could be, which the server leaves drawing.
    let mut behind = common::open_frames_saying(&server, &first(0, "pane"), Some(false));
    assert_eq!(told(&mut behind), Some(ToView::Pause));
    let mut old = std::os::unix::net::UnixStream::connect(server.socket()).unwrap();
    let hello = ClientMsg::Frames {
        pane: first(0, "pane"),
        resting: Some(false),
        pauses: false,
        windows: false,
    };
    old.write_all(&proto::encode_client(&hello)).unwrap();
    assert_eq!(told(&mut old), Some(ToView::Wake));
    let mut view = common::open_frames_saying(&server, &first(0, "pane"), Some(false));
    assert_eq!(told(&mut view), Some(ToView::Pause));
    server.ok(&["select-tab", "-t", &first(0, "tab")]);
    assert_eq!(told(&mut view), Some(ToView::Wake));
    client.wait_sent("the frame it missed", b"a=f,");
    // With no terminal left, it stops too.
    client.detach();
    assert_eq!(told(&mut view), Some(ToView::Pause));
}

/// A view is told the window of the terminal showing its tab, its cell and
/// its screen's scale, though another terminal said its own later, and is
/// told as it changes; and another view's zoom, but not its own.
#[test]
fn a_view_is_told_the_window_that_shows_it_and_another_s_zoom() {
    let server = TestServer::start();
    let mut client = server.attach_as("xterm-kitty", 100, 30);
    client.wait_text("$");
    let mut elsewhere = common::TestClient::attach_with(
        &server.socket(),
        Some("elsewhere"),
        100,
        30,
        None,
        "xterm-kitty",
    );
    elsewhere.wait_text("$");
    client.resize_on(100, 30, (1100, 720), Some(200));
    elsewhere.resize_on(100, 30, (800, 480), Some(100));
    let list = server.list();
    let open = |session: usize| {
        let pane = &list["sessions"][session]["tabs"][0]["panes"][0]["id"];
        let mut view = std::os::unix::net::UnixStream::connect(server.socket()).unwrap();
        let hello = ClientMsg::Frames {
            pane: pane.as_str().unwrap().into(),
            resting: Some(false),
            pauses: true,
            windows: true,
        };
        view.write_all(&proto::encode_client(&hello)).unwrap();
        view
    };
    // Told whether to have Chrome first, which a starting view waits for.
    let window = |cell, scale| {
        Some(ToView::Window(Window {
            cell: Some(cell),
            scale: Some(scale),
        }))
    };
    let mut view = open(0);
    assert_eq!(told(&mut view), Some(ToView::Wake));
    assert_eq!(told(&mut view), window((11, 24), 200));
    let mut other = open(1);
    assert_eq!(told(&mut other), Some(ToView::Wake));
    assert_eq!(told(&mut other), window((8, 16), 100));
    // Moved to a screen of another scale.
    client.resize_on(100, 30, (600, 360), Some(100));
    assert_eq!(told(&mut view), window((6, 12), 100));
    other
        .write_all(&proto::encode_client(&ClientMsg::Zoomed))
        .unwrap();
    assert_eq!(told(&mut view), Some(ToView::Zoom));
    view.write_all(&proto::encode_client(&ClientMsg::Zoomed))
        .unwrap();
    assert_eq!(
        told(&mut other),
        Some(ToView::Zoom),
        "the first's, not its own"
    );
}

/// What a view is told next.
fn told(view: &mut std::os::unix::net::UnixStream) -> Option<ToView> {
    let long = common::patience() * std::time::Duration::from_secs(10);
    view.set_read_timeout(Some(long)).unwrap();
    match proto::read_server(view) {
        Ok(Some(ServerMsg::View(said))) => Some(said),
        _ => None,
    }
}

#[test]
fn with_the_setting_off_every_way_in_says_so_and_opens_nothing() {
    let server = TestServer::start_with_settings(r#"{"browser_view": false}"#);
    let (code, _, err) = server.run(&["browse-open", "https://example.com"]);
    assert_ne!(code, 0);
    assert!(err.contains("browser view is off"), "{err}");

    let mut client = server.attach(120, 30);
    client.wait_text("$");
    server.ok(&["press", "browse-open"]);
    client.wait_text("browser view is off");
    assert!(
        !server.list().to_string().contains("@browse_view"),
        "a view opened with the setting off"
    );
}

#[test]
fn an_address_that_isnt_https_or_this_computers_is_refused() {
    let server = TestServer::start_with_settings(r#"{"browser_view": true}"#);
    for refused in [
        "file:///etc/passwd",
        "chrome://settings",
        "http://example.com",
    ] {
        let (code, _, err) = server.run(&["browse-open", refused]);
        assert_ne!(code, 0, "{refused} was opened");
        assert!(err.contains("isn't opened"), "{refused}: {err}");
    }
}

#[test]
fn m_k_in_a_tab_with_no_claude_says_so_and_opens_nothing() {
    let server = TestServer::start_with_settings(r#"{"browser_view": true}"#);
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    server.ok(&["press", "browse-newest-artifact"]);
    client.wait_text("no Claude conversation to find artifacts in");
    assert!(
        !server.list().to_string().contains("@browse_view"),
        "a view opened with no artifact"
    );
}

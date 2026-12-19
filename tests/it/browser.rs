//! The browser view: `browse-open` (`switchboard browse`) refusing any
//! address but https:// and this computer's http://, and Settings'
//! `browser_view` off making every way in say so and start nothing, M-k
//! in a tab with no Claude saying so, and the view's frames on their own
//! channel reaching a terminal as only what changed.

use crate::common::{self, TestServer};

#[test]
fn a_view_s_frames_reach_a_kitty_terminal_as_only_what_changed() {
    let server = TestServer::start();
    // Not saying it is local, so the frames go inline rather than in
    // shared memory the test's client would never read.
    let mut client = server.attach_as("xterm-ghostty", 100, 30);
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
    let mut later = server.attach_as("xterm-ghostty", 100, 30);
    later.wait_sent("the newest frame", whole);
    let mut elsewhere = common::TestClient::attach_with(
        &server.socket(),
        Some("elsewhere"),
        100,
        30,
        None,
        "xterm-ghostty",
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
    let mut after = server.attach_as("xterm-ghostty", 100, 30);
    after.wait_text("$");
    after.screen();
    assert!(
        !common::sent(&after.raw, b"i=7,"),
        "a replaced view's frame"
    );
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

//! The browser view: `browse-open` (`switchboard browse`) refusing any
//! address but https:// and this computer's http://, and Settings'
//! `browser_view` off making every way in say so and start nothing, and M-k
//! in a tab with no Claude saying so.

use crate::common::TestServer;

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

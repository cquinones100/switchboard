//! M-p's "Read this view again" (src/views/again.rs): the PR view beside
//! the pane asked on its socket, the link reader and the CI log reading
//! again on it with their place kept, and the palette listing it only with
//! one view to act on whose service is on. And M-p with the PR view in
//! front: the view asked on the same socket what it offers, its rows
//! first, and a pick run in the view.

use crate::common::{self, TestServer};
use serde_json::{Value, json};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixListener;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use switchboard::demo::services::{Fake, Reply, Service};

fn start() -> TestServer {
    TestServer::start_with_settings(&json!({"notifications": false, "tips": false}).to_string())
}

/// The first tab's panes, as `list` gives them.
fn panes(server: &TestServer) -> Vec<Value> {
    server.list()["sessions"][0]["tabs"][0]["panes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn pane(server: &TestServer, id: &str) -> Value {
    panes(server)
        .into_iter()
        .find(|p| p["id"] == id)
        .unwrap_or_else(|| panic!("no pane {id}"))
}

/// The first pane, and a second split off beside it running `command`
/// (a shell with none), the first keeping the focus.
fn two_panes(server: &TestServer, command: &[&str]) -> (String, String) {
    let first = panes(server)[0]["id"].as_str().unwrap().to_string();
    let mut args = vec!["split", "-t", &first];
    args.extend(command);
    let second = server.ok(&args).trim().to_string();
    server.ok(&["select-pane", "-t", &first]);
    (first, second)
}

/// Marks `pane` as a following view, with `marks` beside, as the server
/// does as it opens one.
fn mark(server: &TestServer, pane: &str, marks: &[(&str, &str)]) {
    server.ok(&["set", "-t", pane, "@view_follows", "1"]);
    for (name, value) in marks {
        server.ok(&["set", "-t", pane, name, value]);
    }
}

/// Waits until `pane`'s screen satisfies `ok`, giving it.
fn wait_screen(server: &TestServer, pane: &str, what: &str, ok: impl Fn(&str) -> bool) -> String {
    let deadline = common::deadline(Duration::from_secs(20));
    loop {
        let screen = server.ok(&["capture-pane", "-t", pane]);
        if ok(&screen) {
            return screen;
        }
        assert!(Instant::now() < deadline, "{what}:\n{screen}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn it_asks_the_pr_view_beside_claude_to_read_again_keeping_the_focus() {
    let server = start();
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    let (first, view) = two_panes(&server, &[]);
    mark(&server, &view, &[("@pr_view", "1")]);
    let digits: String = view.chars().filter(char::is_ascii_digit).collect();
    let socket = server.state.join(format!("view-{digits}.sock"));
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    listener.set_nonblocking(true).unwrap();

    server.ok(&["press", "refresh-view"]);
    let deadline = common::deadline(Duration::from_secs(10));
    let stream = loop {
        match listener.accept() {
            Ok((stream, _)) => break stream,
            Err(_) => {
                assert!(Instant::now() < deadline, "nothing asked the view");
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    };
    stream.set_nonblocking(false).unwrap();
    let mut line = String::new();
    BufReader::new(stream.try_clone().unwrap())
        .read_line(&mut line)
        .unwrap();
    // `reread` alone, which the view takes as r, saying why it couldn't.
    assert_eq!(line.trim_end(), "reread");
    (&stream).write_all(b"ok\n").unwrap();
    assert_eq!(pane(&server, &first)["active"], true, "the focus stays");
}

#[test]
fn m_p_with_the_pr_view_in_front_lists_its_commands_first_and_runs_a_pick_in_it() {
    let server = start();
    let mut client = server.attach(140, 36);
    client.wait_text("$");
    let (_, view) = two_panes(&server, &[]);
    mark(&server, &view, &[("@pr_view", "1")]);
    server.ok(&["select-pane", "-t", &view]);
    let digits: String = view.chars().filter(char::is_ascii_digit).collect();
    let socket = server.state.join(format!("view-{digits}.sock"));
    let _ = std::fs::remove_file(&socket);
    let listener = UnixListener::bind(&socket).unwrap();
    // A view whose PR has conflicts: it offers reading it again and the
    // conflicts' command, as the pager does (`Pager::offered`).
    let heard = Arc::new(Mutex::new(Vec::<String>::new()));
    std::thread::spawn({
        let heard = heard.clone();
        move || {
            for stream in listener.incoming().flatten() {
                let mut line = String::new();
                BufReader::new(stream.try_clone().unwrap())
                    .read_line(&mut line)
                    .unwrap();
                let line = line.trim_end().to_string();
                let reply = if line == "palette" {
                    r#"ok {"note":null,"commands":[{"name":"read-again","key":"","tag":""},{"name":"resolve-conflicts","key":"","tag":""}]}"#
                } else {
                    "ok"
                };
                let _ = (&stream).write_all(format!("{reply}\n").as_bytes());
                heard.lock().unwrap().push(line);
            }
        }
    });

    client.type_text("\x1bp");
    let screen = client.wait_text("PR: Read it again");
    assert!(
        screen
            .iter()
            .any(|l| l.contains("PR: Type /resolve-conflicts")),
        "{screen:#?}"
    );
    let row = |screen: &[String], words: &str| screen.iter().position(|l| l.contains(words));
    let read = row(&screen, "PR: Read it again").unwrap();
    assert!(
        screen[read].split_whitespace().any(|w| w == "r"),
        "its key in the view: {:?}",
        screen[read]
    );
    assert!(
        !screen
            .iter()
            .any(|l| l.contains("PR: See the failing checks")),
        "only what the view offers"
    );

    // Typed, the view's match stays above the workspace's.
    client.type_text("read");
    let screen = client.wait_for("the matches", |s| {
        s.iter().any(|l| l.contains("Read this view again"))
            && s.iter().any(|l| l.contains("PR: Read it again"))
    });
    assert!(
        row(&screen, "PR: Read it again") < row(&screen, "Read this view again"),
        "{screen:#?}"
    );
    client.type_text("\r");
    let deadline = common::deadline(Duration::from_secs(10));
    while !heard.lock().unwrap().iter().any(|l| l == "run read-again") {
        assert!(
            Instant::now() < deadline,
            "the pick never reached the view: {:?}",
            heard.lock().unwrap()
        );
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Sixty numbered paragraphs, each with `word`.
fn paragraphs(word: &str) -> String {
    (0..60).map(|n| format!("line {n} {word}\n\n")).collect()
}

#[test]
fn the_link_reader_reads_the_page_again_where_it_was() {
    let page = Arc::new(Mutex::new(paragraphs("before")));
    let site = Fake::start(Service::Web, {
        let page = page.clone();
        move |_| {
            let text = page.lock().unwrap().clone();
            Some(Reply::bytes(200, "text/markdown", text))
        }
    });
    let server = start();
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    let url = format!("{}/notes", site.url);
    let (first, view) = two_panes(&server, &[common::BIN, "link-view", &url]);
    mark(&server, &view, &[("@link_view", "1"), ("@link_url", &url)]);
    wait_screen(&server, &view, "the page", |s| s.contains("line 0 before"));
    server.ok(&["send-keys", "-t", &view, "G"]);
    wait_screen(&server, &view, "its end", |s| s.contains("line 59 before"));

    *page.lock().unwrap() = paragraphs("after");
    server.ok(&["press", "refresh-view"]);
    let screen = wait_screen(&server, &view, "the new copy", |s| s.contains("after"));
    assert!(
        screen.contains("line 59 after") && !screen.contains("line 0 after"),
        "where it was:\n{screen}"
    );
    assert_eq!(pane(&server, &first)["active"], true, "the focus stays");
}

/// Eighty numbered steps, each with `word`.
fn steps(word: &str) -> String {
    (0..80).map(|n| format!("step {n} {word}\n")).collect()
}

#[test]
fn the_ci_log_reads_github_again_where_it_was() {
    let log = Arc::new(Mutex::new(steps("first")));
    let github = Fake::github("test-token", {
        let log = log.clone();
        move |request| {
            (request.path() == "/repos/acme/app/actions/jobs/77/logs")
                .then(|| Reply::json(200, Value::String(log.lock().unwrap().clone())))
        }
    });
    let server = TestServer::start_with_env_and_settings(
        &[
            ("GH_TOKEN", "test-token"),
            ("SWITCHBOARD_GITHUB_API", &github.url),
        ],
        &json!({"notifications": false, "tips": false}).to_string(),
    );
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    let command = [
        common::BIN,
        "view",
        "--log",
        "--repo",
        "acme/app",
        "--job",
        "77",
    ];
    let (first, view) = two_panes(&server, &command);
    mark(&server, &view, &[("@ci_log", "1")]);
    // No copy kept, so GitHub's, opened at its end.
    wait_screen(&server, &view, "the log", |s| s.contains("step 79 first"));
    server.ok(&["send-keys", "-t", &view, "g"]);
    wait_screen(&server, &view, "its top", |s| s.contains("step 0 first"));

    *log.lock().unwrap() = steps("second");
    server.ok(&["press", "refresh-view"]);
    let screen = wait_screen(&server, &view, "GitHub's new log", |s| s.contains("second"));
    assert!(
        screen.contains("step 0 second") && !screen.contains("step 79 second"),
        "where it was, not at the end:\n{screen}"
    );
    assert_eq!(pane(&server, &first)["active"], true, "the focus stays");
}

/// Whether M-p lists "Read this view again", typed for in the palette.
fn listed(server: &TestServer, client: &mut common::TestClient) -> bool {
    server.ok(&["press", "palette"]);
    client.wait_text("╭─ Actions");
    client.type_text("Read this view again");
    let screen = client.wait_text("Read this view again▏");
    let found = screen
        .iter()
        .any(|l| l.contains("Read this view again: the PR"));
    client.type_text("\x1b");
    client.wait_for("the palette to close", |s| {
        !s.iter().any(|l| l.contains("╭─ Actions"))
    });
    found
}

#[test]
fn the_palette_lists_it_only_with_one_view_whose_service_is_on() {
    let server = start();
    let mut client = server.attach(140, 40);
    client.wait_text("$");
    let (first, view) = two_panes(&server, &[]);
    assert!(!listed(&server, &mut client), "no view");

    mark(&server, &view, &[("@checks_view", "1")]);
    assert!(listed(&server, &mut client), "one view");

    let other = server.ok(&["split", "-t", &first]).trim().to_string();
    let page = [("@link_view", "1"), ("@link_url", "https://example.com/a")];
    mark(&server, &other, &page);
    server.ok(&["select-pane", "-t", &first]);
    assert!(!listed(&server, &mut client), "two views, Claude focused");

    // On one of them, it acts on that one.
    server.ok(&["select-pane", "-t", &view]);
    assert!(listed(&server, &mut client), "the focused view");

    // The checks view is GitHub's: with GitHub off, it isn't listed.
    common::write_settings(
        &server.home,
        json!({"notifications": false, "tips": false, "github": false}),
    );
    let deadline = common::deadline(Duration::from_secs(10));
    while listed(&server, &mut client) {
        assert!(Instant::now() < deadline, "listed with GitHub off");
    }
    // Two views stay none with one's service off: never the web page.
    server.ok(&["select-pane", "-t", &first]);
    assert!(!listed(&server, &mut client), "two views, GitHub off");
}

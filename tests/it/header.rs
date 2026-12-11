//! The workspace as someone sees it, against a server of the test's own: a
//! header over the tab's panes naming it with the keys of what it can show
//! in Claude's place, the kit's keycaps ending in half circles on a
//! terminal that draws them, and its ⌘ Commands button opening and closing
//! the palette, and again under the panes with `tab_header_bottom` on. With pictures drawn as sixel (src/mux/sixel), never over the
//! header or on the last row a pane now reaches, never from mission
//! control's copy of a tab's screen, and drawn by the image view in
//! Claude's place. M-h's history of a tab, mission control's Settings as a
//! board of categories beside the options of the one in front, and the
//! palette's theme toggle setting the theme.

use crate::common;

use common::{TestClient, TestServer};
use serde_json::{Value, json};

const ALT: &str = "\x1b";

/// Settings for the tests: no sidebar, desktop notifications or tips, and
/// these.
fn settings(server: &TestServer, extra: Value) {
    common::write_settings(&server.home, all_settings(extra));
}

/// The settings `settings` writes, `extra` over them.
fn all_settings(extra: Value) -> Value {
    let mut all = json!({"notifications": false, "tips": false, "sidebar": false});
    for (k, v) in extra.as_object().unwrap() {
        all[k] = v.clone();
    }
    all
}

/// A server started with what `settings` writes, so they hold from its
/// first draw.
fn start(extra: Value) -> TestServer {
    TestServer::start_with_settings(&all_settings(extra).to_string())
}

/// A left click at a cell (0-based), pressed and let go, as SGR mouse.
fn click(client: &mut TestClient, col: usize, row: usize) {
    client.send(format!("\x1b[<0;{};{}M", col + 1, row + 1).as_bytes());
    client.send(format!("\x1b[<0;{};{}m", col + 1, row + 1).as_bytes());
}

/// The column `text` starts at in a line, counted in characters.
fn column(line: &str, text: &str) -> usize {
    let at = line
        .find(text)
        .unwrap_or_else(|| panic!("{text:?} in {line:?}"));
    line[..at].chars().count()
}

#[test]
fn a_header_names_the_tab_over_its_panes() {
    let server = start(json!({}));
    let mut client = server.attach(90, 24);
    client.wait_text("$");
    let screen = client.wait_for("the header", |s| s[2].contains("M-c Claude"));
    assert!(
        screen[2].contains("M-d  Diff") && screen[2].contains("M-v  PR"),
        "every view's key: {:?}",
        screen[2]
    );
    assert!(
        screen[3].starts_with("───"),
        "a rule under the keys: {:?}",
        screen[3]
    );
    // The pane takes the rest: all but the header's four rows.
    client.wait_for("the pane under the header", |_| {
        server.list()["sessions"][0]["tabs"][0]["panes"][0]["rows"] == 20
    });
}

#[test]
fn tab_header_bottom_repeats_the_header_under_the_panes_and_its_keys_click() {
    let server = start(json!({"tab_header_bottom": true}));
    let mut client = server.attach(90, 24);
    client.wait_text("$");
    let screen = client.wait_for("the header at the top and the bottom", |s| {
        s[0].contains("○ 1 ") && s[20].contains("○ 1 ") && s[22].contains("M-d  Diff")
    });
    assert_eq!(screen[0], screen[20], "the same first row");
    assert!(screen[23].starts_with("───"), "its rule: {:?}", screen[23]);
    // The pane takes what the two headers leave.
    client.wait_for("the pane between the headers", |_| {
        server.list()["sessions"][0]["tabs"][0]["panes"][0]["rows"] == 16
    });
    // M-d in the bottom header does what the top one's does: here, with
    // no repository, says there is no diff to show.
    let line = screen[22].clone();
    click(&mut client, column(&line, "M-d"), 22);
    client.wait_text("Not in a git repository");
    client.send(b"\x1b");
    client.wait_for("the message closed", |s| {
        !s.iter().any(|l| l.contains("Not in a git repository"))
    });
    // Off, the panes reach the bottom as before.
    settings(&server, json!({"tab_header_bottom": false}));
    client.wait_for("the pane to the bottom", |s| {
        server.list()["sessions"][0]["tabs"][0]["panes"][0]["rows"] == 20
            && !s[20].contains("○ 1 ")
            && !s[22].contains("M-d  Diff")
    });
}

#[test]
fn the_header_says_the_tabs_number_before_its_name() {
    let server = start(json!({"sidebar": false}));
    let mut client = server.attach(120, 24);
    client.wait_for("the first tab's number", |s| s[0].contains("○ 1 "));
    server.ok(&["new-tab"]);
    client.wait_for("the second tab's number", |s| s[0].contains("○ 2 "));
}

#[test]
fn a_ghostty_terminal_gets_half_circles_and_another_gets_spaces() {
    let server = start(json!({}));
    let mut ghostty = server.attach_as("xterm-ghostty", 90, 24);
    let screen = ghostty.wait_for("the header's keycaps", |s| s[2].contains("M-d"));
    assert!(
        screen[2].contains("\u{E0B6}M-d\u{E0B4} Diff"),
        "half circles at the key's ends: {:?}",
        screen[2]
    );
    let mut other = server.attach_as("xterm-256color", 90, 24);
    let screen = other.wait_for("the header's keycaps", |s| s[2].contains("M-d"));
    assert!(
        screen[2].contains(" M-d  Diff") && !screen[2].contains('\u{E0B6}'),
        "spaces in their place: {:?}",
        screen[2]
    );
}

// ── Pictures drawn as sixel ─────────────────────────────────────────────────

/// The pictures drawn as sixel in what a client was sent, leaving out the
/// one-cell sixels that round the ends of the header's and mission
/// control's pills (src/mux/graphics.rs's `Ends::Pictures`).
fn pictures(raw: &[u8]) -> Vec<((usize, usize), (u32, u32))> {
    common::sixels(raw)
        .into_iter()
        .filter(|(_, (w, _))| *w > 13)
        .collect()
}

/// A server with UX 2.0 on and pictures drawn as sixel, and a terminal
/// attached that answered its cell is 13 by 25 pixels; gives the first
/// pane, allowed to send pictures.
fn sixel_server(cols: u16, rows: u16) -> (TestServer, common::TestClient, String) {
    let server = TestServer::start_with_settings(
        r#"{"image_protocol": "sixel", "notifications": false, "tips": false, "sidebar": false}"#,
    );
    let mut client = server.attach(cols, rows);
    client.wait_for("the header", |s| s[2].contains("M-c Claude"));
    client.wait_sent("the terminal asked for its cell", b"\x1b[16t");
    client.send(b"\x1b[6;25;13t");
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    server.ok(&["set", "-t", &pane, "@allow_passthrough", "1"]);
    (server, client, pane)
}

/// Has `pane` show the four-colour picture (`common::four_colours`) as
/// Notes gives one, id 42, four cells by two: the pane cleared, the
/// picture's rows put at the pane's row `at` (1-based) and the one under
/// it, each after "Q7" and moved to rather than reached by a newline, so
/// nothing scrolls but `scroll` rows scrolled up after; then `done` said
/// on the pane's tenth row, which is waited for.
fn picture_at(
    server: &TestServer,
    client: &mut common::TestClient,
    pane: &str,
    at: u16,
    scroll: u16,
    done: &str,
) {
    use switchboard::notes::images::Picture;
    let png = server.dir.path().join("four.png");
    common::four_colours(&png, 40);
    let mut out = format!(
        "\x1b_Ga=T,U=1,f=100,t=f,q=2,i=42,c=4,r=2;{}\x1b\\\x1b[H\x1b[2J",
        switchboard::util::base64(png.to_string_lossy().as_bytes())
    );
    for row in 0..2 {
        out.push_str(&format!("\x1b[{};1HQ7\x1b[38;2;0;0;42m", at + row));
        for col in 0..4 {
            out.push_str(&Picture::cell(row, col));
        }
        out.push_str("\x1b[0m");
    }
    if scroll > 0 {
        out.push_str(&format!("\x1b[{scroll}S"));
    }
    out.push_str("\x1b[10;1H");
    let file = server.dir.path().join(format!("picture-{at}-{scroll}.out"));
    std::fs::write(&file, out).unwrap();
    let (head, tail) = done.split_at(done.len() / 2);
    server.ok(&[
        "send-keys",
        "-t",
        pane,
        "-l",
        &format!("cat {}; echo {head}''{tail}", file.display()),
    ]);
    server.ok(&["send-keys", "-t", pane, "Enter"]);
    client.wait_text(done);
}

#[test]
fn a_picture_drawn_as_sixel_is_cut_under_the_header_and_short_of_the_last_row() {
    let (server, mut client, pane) = sixel_server(100, 30);
    // The picture's first row scrolled up out of the pane: its second is
    // the pane's top row, the screen's fifth, under the header's four, and
    // drawn there alone (one cell of 25 pixels, made 24, whole bands),
    // the picture's lower half: blue and yellow, no red.
    picture_at(&server, &mut client, &pane, 1, 1, "under-header");
    let screen = client.screen();
    assert!(screen[3].starts_with("───"), "the header: {screen:?}");
    assert!(screen[4].starts_with("Q7"), "{screen:?}");
    client.wait_sent(
        "its second row drawn at the pane's top",
        b"\x1b[5;3H\x1bP0;1;0q\"1;1;52;24",
    );
    let sixel = common::sixel_at(&client.raw, 4, 2).unwrap();
    assert!(sixel.contains(";2;0;0;100") && sixel.contains(";2;100;100;0"));
    assert!(!sixel.contains(";2;100;0;0"), "{sixel:?}");
    // With no status line the pane reaches the screen's last row, where a
    // sixel would scroll the screen: a picture whose second row is there
    // is drawn as its first row alone, the last row left blank.
    let before = client.raw.len();
    picture_at(&server, &mut client, &pane, 25, 0, "at-bottom");
    client.wait_sent(
        "its first row drawn above the last",
        b"\x1b[29;3H\x1bP0;1;0q\"1;1;52;24",
    );
    let screen = client.screen();
    assert_eq!(screen[29], "Q7", "the last row's cells blank: {screen:?}");
    // Nothing ever drawn over the header or reaching the last row (its
    // cells 25 pixels tall), and no placeholder sent.
    let drawn = pictures(&client.raw);
    for ((line, _), (_, height)) in &drawn {
        assert!(*line >= 4, "over the header: {drawn:?}");
        let rows = (*height as usize).div_ceil(25);
        assert!(line + rows < 30, "on the last row: {drawn:?}");
    }
    assert!(
        common::sixels(&client.raw[before..]).contains(&((28, 2), (52, 24))),
        "{drawn:?}"
    );
    assert!(!common::sent(&client.raw, "\u{10EEEE}".as_bytes()));
}

#[test]
fn mission_control_s_cards_show_a_picture_s_cells_blank_and_draw_no_piece_of_it() {
    let (server, mut client, pane) = sixel_server(140, 36);
    client.wait_text("$");
    let (line, col) = server.show_picture(&mut client, &pane);
    let at = format!("\x1b[{};{}H\x1bP0;1;0q\"1;1;52;48", line + 1, col + 1);
    client.wait_sent("the picture drawn", at.as_bytes());
    // Mission control over the tab, pinned so it is a card, showing the
    // pane's last lines as a tab with no Claude does, the picture's cells
    // among them, copied from the pane: blank there, and drawn nowhere,
    // the picture under mission control erased.
    let tab = server.list()["sessions"][0]["tabs"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    server.ok(&["set", "-t", &tab, "@pinned", "1"]);
    let before = client.raw.len();
    client.type_text("\x1b ");
    client.wait_text("MISSION CONTROL");
    let erased = format!("\x1b[{};{}H\x1b[4X", line + 1, col + 1);
    client.wait_sent("the picture erased", erased.as_bytes());
    let screen = client.wait_for("the card drawn whole", |s| {
        s.iter().filter(|l| l.contains("│ Q7")).count() == 2
    });
    assert!(
        pictures(&client.raw[before..]).is_empty(),
        "no piece of it drawn over mission control: {:?}\n{}",
        pictures(&client.raw[before..]),
        screen.join("\n")
    );
    assert!(!common::sent(&client.raw, "\u{10EEEE}".as_bytes()));
}

#[test]
fn the_ticket_image_view_in_claude_s_place_draws_its_page_as_sixel() {
    use switchboard::views::image::page::Parts;
    use switchboard::views::image::render::{Shot, View};
    // Linear moved to a port nothing listens on: the view shows the
    // ticket as last read and drawn, from the cache, and its read again
    // fails quietly.
    let server = TestServer::start_with_env_and_settings(
        &[("SWITCHBOARD_LINEAR_API", "http://127.0.0.1:9")],
        &all_settings(json!({"image_protocol": "sixel", "github": false})).to_string(),
    );
    let parts = Parts {
        title: "Fix the login".into(),
        number: "ENG-1".into(),
        html: "<p>hi</p>".into(),
        ..Parts::default()
    };
    let cache = server.home.join(".cache/switchboard");
    let text = cache.join("pr-image/ENG-1.json");
    std::fs::create_dir_all(text.parent().unwrap()).unwrap();
    std::fs::write(&text, serde_json::to_string(&parts).unwrap()).unwrap();
    let page = server.dir.path().join("page.png");
    common::four_colours(&page, 64);
    // A page four rows tall, kept for the pane the view takes: Claude's,
    // 100 by 26 under the header, its cells 8 by 16 pixels (the view
    // draws twice that).
    let view = View::new(100, 26, (16, 32));
    let shot = Shot {
        file: page,
        rows: 4,
        from: 0.0,
    };
    switchboard::views::image::cache::Cache::at(cache).save_pages(&parts, &view, &[shot]);

    let mut client = server.attach(100, 30);
    client.wait_for("the header", |s| s[2].contains("M-c Claude"));
    client.wait_text("$");
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    server.ok(&["set", "-t", &pane, "@tab_name", "ENG-1 the login"]);
    server.ok(&["press", "ticket-image"]);
    // In the pane's place, the only pane, allowed to send pictures.
    let deadline = common::deadline(std::time::Duration::from_secs(10));
    loop {
        let list = server.list();
        let panes = list["sessions"][0]["tabs"][0]["panes"].as_array().unwrap();
        let options = &panes[0]["options"];
        if panes.len() == 1 && options["@in_place"] == "ticket-image" {
            assert_eq!(options["@allow_passthrough"], "1", "{list}");
            break;
        }
        assert!(std::time::Instant::now() < deadline, "{list}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // Its page drawn as sixel from the pane's top left, under the header:
    // its 100 by 4 cells of the sixel's 10 by 20 pixels, made whole bands.
    client.wait_sent("the page drawn", b"\x1b[5;1H\x1bP0;1;0q\"1;1;1000;78");
    assert!(!common::sent(&client.raw, "\u{10EEEE}".as_bytes()));
}

/// `switchboard hook <event>` in `pane`, as Claude Code runs it.
fn hook(server: &TestServer, pane: &str, event: &str, input: Value) {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let mut child = Command::new(common::BIN)
        .args(["hook", event])
        .env("HOME", &server.home)
        .env("SWITCHBOARD_STATE_DIR", &server.state)
        .env("SWITCHBOARD", server.socket())
        .env("SWITCHBOARD_PANE", pane)
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("switchboard runs");
    let _ = child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(input.to_string().as_bytes());
    assert!(child.wait().expect("the hook ends").success());
}

#[test]
fn m_h_shows_the_tabs_history_under_its_screen_and_moves_through_time() {
    let server = start(json!({}));
    let mut client = server.attach(120, 40);
    client.wait_for("the header", |s| s[2].contains("M-h  History"));
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    // A transcript of twenty minutes: a turn, then a commit.
    let now = jiff::Timestamp::now().as_second();
    let at = |ago: i64| jiff::Timestamp::from_second(now - ago).unwrap().to_string();
    let transcript = server.home.join("t.jsonl");
    let lines = [
        json!({"type": "user", "timestamp": at(1200), "message": {"content": "fix it"}}),
        json!({"type": "assistant", "timestamp": at(600), "message": {
            "usage": {"input_tokens": 40_000},
            "content": [{"type": "tool_use", "id": "c1", "name": "Bash", "input": {"command": "git commit -m x"}}]}}),
        json!({"type": "user", "timestamp": at(590), "message": {"content": [
            {"type": "tool_result", "tool_use_id": "c1", "content": "[main a1c3e52] x"}]}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(&transcript, text).unwrap();
    let payload = json!({"session_id": "s1", "transcript_path": transcript, "cwd": server.home});
    hook(&server, &pane, "SessionStart", payload.clone());
    hook(&server, &pane, "UserPromptSubmit", payload);
    client.send(b"\x1bh");
    let screen = client.wait_for("the timeline", |s| {
        s.iter().any(|l| l.contains("• a1c3e52"))
    });
    assert!(screen.iter().any(|l| l.contains("h/l move in time")));
    assert!(screen.iter().any(|l| l.trim_start().starts_with("state")));
    assert!(screen.iter().any(|l| l.contains("20% now")), "{screen:#?}");
    // The turn before now, which the header says is the moment shown.
    client.send(b"[");
    client.wait_for("the moment shown in the header", |s| {
        s[0].contains("viewing ")
    });
    client.send(b"\x1b");
    client.wait_for("back to now", |s| !s[0].contains("viewing "));
    client.send(b"\x1b");
    client.wait_for("closed", |s| {
        !s.iter().any(|l| l.contains("h/l move in time"))
    });
}

/// Waits until the first pane's `claude.session` in `list` is `session`.
fn wait_session(server: &TestServer, session: &str) {
    let deadline = common::deadline(std::time::Duration::from_secs(10));
    while server.list()["sessions"][0]["tabs"][0]["panes"][0]["claude"]["session"] != session {
        assert!(
            std::time::Instant::now() < deadline,
            "the sidebar never read the session"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

#[test]
fn m_h_opens_the_history_of_a_claude_that_has_run_no_hook() {
    let server = start(json!({}));
    let mut client = server.attach(120, 40);
    client.wait_for("the header", |s| s[2].contains("M-h  History"));
    let pane = &server.list()["sessions"][0]["tabs"][0]["panes"][0];
    let pid = pane["pid"].as_u64().unwrap();
    // A session Claude Code wrote for the pane's program, as one restarted
    // on a new build finds it, and its transcript: a turn, then a commit.
    let now = jiff::Timestamp::now().as_second();
    let at = |ago: i64| jiff::Timestamp::from_second(now - ago).unwrap().to_string();
    let project = server.home.join(".claude/projects/p");
    std::fs::create_dir_all(&project).unwrap();
    let lines = [
        json!({"type": "user", "timestamp": at(1200), "message": {"content": "fix it"}}),
        json!({"type": "assistant", "timestamp": at(600), "message": {
            "content": [{"type": "tool_use", "id": "c1", "name": "Bash", "input": {"command": "git commit -m x"}}]}}),
        json!({"type": "user", "timestamp": at(590), "message": {"content": [
            {"type": "tool_result", "tool_use_id": "c1", "content": "[main a1c3e52] x"}]}}),
    ];
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(project.join("s1.jsonl"), text).unwrap();
    let sessions = server.home.join(".claude/sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    let file = json!({"pid": pid, "sessionId": "s1", "entrypoint": "cli"});
    std::fs::write(sessions.join(format!("{pid}.json")), file.to_string()).unwrap();
    wait_session(&server, "s1");
    client.send(b"\x1bh");
    let screen = client.wait_for("the timeline", |s| {
        s.iter().any(|l| l.contains("• a1c3e52"))
    });
    assert!(screen.iter().any(|l| l.contains("h/l move in time")));
    // A moment from before the server started shows its turn, read from
    // the transcript; its screen wasn't kept.
    client.send(b"[");
    client.wait_for("the turn then", |s| {
        s.iter().any(|l| l.contains("› fix it"))
    });
    client.send(b"s");
    client.wait_for("no screen from then", |s| {
        s.iter().any(|l| l.contains("No screen was kept from then"))
    });
}

/// Writes a transcript of one turn, `ago` seconds back, to `name` in the
/// test's home.
fn one_turn(server: &TestServer, name: &str, ago: i64, prompt: &str) -> std::path::PathBuf {
    let now = jiff::Timestamp::now().as_second();
    let at = |ago: i64| jiff::Timestamp::from_second(now - ago).unwrap().to_string();
    let lines = [
        json!({"type": "user", "timestamp": at(ago), "message": {"content": prompt}}),
        json!({"type": "assistant", "timestamp": at(ago - 30), "message": {
            "content": [{"type": "text", "text": format!("Answered: {prompt}")}]}}),
    ];
    let file = server.home.join(name);
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    std::fs::write(&file, text).unwrap();
    file
}

/// A pane whose Claude session `/wt` replaced: s1 in the clone, then s2 in
/// a worktree.
fn replaced_session(server: &TestServer, pane: &str) {
    let first = one_turn(server, "s1.jsonl", 3000, "the first session's prompt");
    let second = one_turn(server, "s2.jsonl", 600, "the second session's prompt");
    let payload = json!({"session_id": "s1", "transcript_path": first, "cwd": server.home});
    hook(server, pane, "SessionStart", payload.clone());
    hook(server, pane, "UserPromptSubmit", payload);
    let worktree = server.home.join("wt");
    let payload = json!({"session_id": "s2", "transcript_path": second, "cwd": worktree, "source": "startup"});
    hook(server, pane, "SessionStart", payload.clone());
    hook(server, pane, "UserPromptSubmit", payload);
}

/// M-h, then `{`: the session before, from its first turn.
fn reach_the_session_before(client: &mut TestClient) {
    client.send(b"\x1bh");
    client.wait_for("the session now", |s| {
        s.iter()
            .any(|l| l.contains("› the second session's prompt"))
    });
    client.send(b"{");
    let screen = client.wait_for("the session before", |s| {
        s.iter().any(|l| l.contains("› the first session's prompt"))
    });
    assert!(
        screen[0].contains("session 1 of 2 · before /wt"),
        "{screen:#?}"
    );
    assert!(
        screen
            .iter()
            .any(|l| l.contains("Answered: the first session's prompt"))
    );
}

#[test]
fn m_h_reaches_the_session_a_new_one_replaced_in_the_pane() {
    let server = start(json!({}));
    let mut client = server.attach(120, 40);
    client.wait_for("the header", |s| s[2].contains("M-h  History"));
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    replaced_session(&server, &pane);
    reach_the_session_before(&mut client);
    // `/` and a word from the session's prompt, then back to the session now.
    client.send(b"}");
    client.wait_for("the session now", |s| {
        s.iter()
            .any(|l| l.contains("› the second session's prompt"))
    });
    client.send(b"/second\r");
    client.wait_for("the match", |s| {
        s.iter().any(|l| l.contains("/second turn 1 of 1 found"))
    });
}

#[test]
fn a_panes_earlier_sessions_survive_a_restart_in_place() {
    let server = start(json!({}));
    let mut client = server.attach(120, 40);
    client.wait_for("the header", |s| s[2].contains("M-h  History"));
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    replaced_session(&server, &pane);
    let (code, out, err) = server.run(&["upgrade"]);
    assert_eq!(code, 0, "{out}{err}\nserver log: {}", server.log());
    let mut client = server.attach(120, 40);
    client.wait_for("the header", |s| s[2].contains("M-h  History"));
    reach_the_session_before(&mut client);
}

#[test]
fn m_h_says_a_tab_with_no_claude_session_has_no_history() {
    let server = start(json!({}));
    let mut client = server.attach(120, 40);
    client.wait_for("the header", |s| s[2].contains("M-h  History"));
    client.send(b"\x1bh");
    client.wait_for("the message", |s| {
        s.iter()
            .any(|l| l.contains("This tab has no Claude session"))
    });
}

#[test]
fn m_h_brings_a_claude_parked_behind_a_tool_back_beside_it() {
    let server = start(json!({}));
    common::stand_in::lazygit(&server.home.join("bin"));
    let mut client = server.attach(120, 40);
    client.wait_for("the header", |s| s[2].contains("M-h  History"));
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let transcript = server.home.join("t.jsonl");
    let line = json!({"type": "user", "timestamp": jiff::Timestamp::now().to_string(), "message": {"content": "fix it"}});
    std::fs::write(&transcript, format!("{line}\n")).unwrap();
    let payload = json!({"session_id": "s1", "transcript_path": transcript, "cwd": server.home});
    hook(&server, &pane, "SessionStart", payload.clone());
    hook(&server, &pane, "UserPromptSubmit", payload);
    server.ok(&["press", "lazygit"]);
    let in_layout = |list: &Value| -> Vec<String> {
        list["sessions"][0]["tabs"][0]["panes"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|p| p["id"].as_str().map(str::to_string))
            .collect()
    };
    let deadline = common::deadline(std::time::Duration::from_secs(10));
    while in_layout(&server.list()).contains(&pane) {
        assert!(
            std::time::Instant::now() < deadline,
            "lazygit never took Claude's place"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // A shell split beside lazygit has the focus.
    server.ok(&["split"]);
    let deadline = common::deadline(std::time::Duration::from_secs(10));
    while in_layout(&server.list()).len() < 2 {
        assert!(std::time::Instant::now() < deadline, "no split");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    client.send(b"\x1bh");
    client.wait_for("the history", |s| {
        s.iter().any(|l| l.contains("h/l move in time"))
    });
    // Claude is beside lazygit again, with the focus, so typing reaches it.
    let list = server.list();
    assert!(in_layout(&list).contains(&pane), "{list:#}");
    let tab = &list["sessions"][0]["tabs"][0];
    let active = tab["panes"]
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["active"] == true)
        .and_then(|p| p["id"].as_str());
    assert_eq!(active, Some(pane.as_str()), "{tab:#}");
}

#[test]
fn settings_moves_by_category_flips_an_option_and_opens_the_file() {
    let server = TestServer::start();
    settings(
        &server,
        json!({"notifications": false, "github": false, "linear": false}),
    );
    // The editor the view's menu starts: one that says what it was given
    // and waits.
    let opened = server.home.join("opened");
    common::stand_in::install(
        &server.home.join("bin/vi"),
        &format!(
            "#!/bin/sh\nprintf '%s' \"$1\" > '{}'\nexec sleep 60\n",
            opened.display()
        ),
    );
    let mut client = server.attach(160, 40);
    client.wait_text("$");
    client.type_text("\x1b ");
    client.wait_text("MISSION CONTROL");
    client.type_text("vsett\r");
    client.wait_for("the board, This computer in front", |s| {
        s.iter().any(|l| l.contains("CATEGORIES"))
            && s.iter().any(|l| l.contains("│ This computer"))
    });
    // l: Integrations, the first category of its own.
    client.type_text("l");
    client.wait_for("Integrations in front", |s| {
        s.iter().any(|l| l.contains("│ Integrations"))
    });
    // l: the next category, Notifications, whose first option is off.
    client.type_text("l");
    client.wait_for("Notifications in front", |s| {
        s.iter().any(|l| l.contains("│ Notifications"))
            && s.iter().any(|l| l.contains("1 changed from its default"))
    });
    // Enter's menu turns it back on: its default, so the file no longer
    // names it.
    client.type_text("\r");
    client.wait_text("Turn it on");
    client.type_text("\r");
    let file = server.home.join(".config/switchboard/settings.json");
    let deadline = common::deadline(std::time::Duration::from_secs(10));
    loop {
        let saved: Value =
            serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap_or_default();
        if saved.get("notifications").is_none() && saved["github"] == false {
            break;
        }
        assert!(std::time::Instant::now() < deadline, "not written: {saved}");
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    // The view's menu: the settings file in your editor, in a tab of its
    // own.
    client.type_text("m");
    client.wait_text("Open settings.json in your editor");
    client.type_text("\r");
    let deadline = common::deadline(std::time::Duration::from_secs(10));
    while std::fs::read_to_string(&opened).unwrap_or_default() != file.to_string_lossy() {
        assert!(
            std::time::Instant::now() < deadline,
            "the editor didn't open it"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
    let list = server.list();
    let tabs = list["sessions"][0]["tabs"].as_array().unwrap();
    assert_eq!(tabs.len(), 2, "{list}");
}

#[test]
fn the_header_says_how_full_the_context_is_once_the_statusline_draws() {
    use std::io::Write;
    use std::process::{Command, Stdio};
    let server = start(json!({}));
    let mut client = server.attach(120, 24);
    client.wait_for("the header", |s| s[2].contains("M-c Claude"));
    let pane = server.list()["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    // The statusline as Claude Code runs it in the pane: the process is
    // what this tests, its telling the server.
    let mut child = Command::new(common::BIN)
        .arg("statusline")
        .env("HOME", &server.home)
        .env("SWITCHBOARD_STATE_DIR", &server.state)
        .env("SWITCHBOARD", server.socket())
        .env("SWITCHBOARD_PANE", &pane)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("switchboard runs");
    let payload = json!({
        "session_id": "s1",
        "model": {"display_name": "Opus"},
        "workspace": {"current_dir": server.home},
        "context_window": {"used_percentage": 61.6}
    });
    let _ = child
        .stdin
        .take()
        .expect("stdin is piped")
        .write_all(payload.to_string().as_bytes());
    assert!(child.wait().expect("the statusline ends").success());
    client.wait_for("the context in the header", |s| s[0].contains("ctx 62%"));
    // A new session's context is its own: gone until its statusline draws.
    hook(&server, &pane, "SessionStart", json!({"source": "clear"}));
    client.wait_for("the context gone", |s| !s[0].contains("ctx"));
}

#[test]
fn the_header_says_how_long_the_tab_has_been_open() {
    let server = start(json!({}));
    let mut client = server.attach(120, 24);
    client.wait_for("the header", |s| s[2].contains("M-c Claude"));
    let tab = server.list()["sessions"][0]["tabs"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let opened = server.ok(&["show", "-t", &tab, "@tab_opened"]);
    let opened: i64 = opened.trim().parse().expect("set as the tab opened");
    server.ok(&[
        "set",
        "-t",
        &tab,
        "@tab_opened",
        &(opened - 72 * 60).to_string(),
    ]);
    client.wait_for("its age in the header", |s| s[0].contains("opened 1h12m"));
    assert_eq!(server.ok(&["show", "-t", &tab, "@tab_age"]).trim(), "1h12m");
}

#[test]
fn the_headers_commands_button_opens_the_palette_and_closes_it() {
    let server = start(json!({}));
    let mut client = server.attach(120, 30);
    let screen = client.wait_for("the button after the keys", |s| {
        s[2].contains("M-e") && s[2].contains("Commands")
    });
    let line = screen[2].clone();
    assert!(
        column(&line, "Commands") > column(&line, "M-e"),
        "at the end of the keys: {line:?}"
    );
    click(&mut client, column(&line, "Commands"), 2);
    client.wait_text("Actions");
    click(&mut client, column(&line, "Commands"), 2);
    client.wait_for("the palette closed", |s| {
        !s.iter().any(|l| l.contains("Actions"))
    });
}

#[test]
fn the_palette_toggles_the_theme() {
    let server = start(json!({}));
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    client.type_text(&format!("{ALT}p"));
    client.wait_text("╭─ Actions");
    client.type_text("Toggle light");
    client.wait_for("the toggle listed", |s| {
        s.iter()
            .any(|l| l.contains("› Toggle light and dark theme"))
    });
    client.type_text("\r");
    let file = server.home.join(".config/switchboard/settings.json");
    let deadline = common::deadline(std::time::Duration::from_secs(10));
    loop {
        let saved: Value = serde_json::from_str(&std::fs::read_to_string(&file).unwrap()).unwrap();
        if saved["theme"] == "light" {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "the theme never turned light: {saved}"
        );
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// Every file under `dir`, its folders' too.
fn files_in(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            files_in(&path, out);
        } else {
            out.push(path);
        }
    }
}

// The header is the only look: nothing reads, writes or mentions the
// setting that once switched between it and the status line.
#[test]
fn no_source_names_the_old_looks_setting() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = Vec::new();
    for dir in ["src", "crates", "assets"] {
        files_in(&root.join(dir), &mut files);
    }
    let setting = ["ux", "2"].concat();
    let naming: Vec<String> = files
        .iter()
        .filter(|f| {
            std::fs::read(f).is_ok_and(|bytes| {
                String::from_utf8_lossy(&bytes)
                    .to_lowercase()
                    .contains(&setting)
            })
        })
        .map(|f| f.strip_prefix(root).unwrap().display().to_string())
        .collect();
    assert!(naming.is_empty(), "{naming:#?}");
}

//! Autopilot (src/autopilot) as someone turns it on,
//! against a server of the test's own: M-p's "Autopilot: work a note"
//! asked from a pane in a throwaway repository, the note picked and the
//! counts kept as they were, and the server opens a background tab for the
//! note's first item running `wt`, marked as the mode's, then one for the
//! next, until the note has nothing left, which it says; its menu's "Land
//! without asking" marks its tabs after a yes; and it follows the note by
//! its stable ID once it is renamed outside Notes. A stand-in
//! `claude` in the test home's `bin` says where it ran, and the notes are in
//! a directory of the test's own, so nothing reads your real ones.

use crate::common;

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant, SystemTime};

use common::stand_in::Claude;
use common::{TempDir, TestClient, TestServer};
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) {
    // The test's repositories and settings alone: no config, hooks or
    // repository of the caller's.
    let out = switchboard::worktree::git_isolated(dir)
        .args(args)
        .env_remove("GIT_CONFIG")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn wait(what: &str, server: &TestServer, mut done: impl FnMut() -> bool) {
    let deadline = common::deadline(std::time::Duration::from_secs(40));
    while !done() {
        assert!(
            Instant::now() < deadline,
            "timed out waiting for {what}\nserver log: {}",
            server.log()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// The tabs the mode opened, by the item each was opened for.
fn opened(server: &TestServer) -> Vec<Value> {
    server.list()["sessions"]
        .as_array()
        .into_iter()
        .flatten()
        .flat_map(|s| s["tabs"].as_array().cloned().unwrap_or_default())
        .filter(|t| t["options"]["@autopilot"].is_string())
        .collect()
}

/// A server with a note "Work" in a notes directory of its own, a stand-in
/// claude and a repository landing through a PR, the mode set up
/// from M-p in a tab there with the counts kept as they were; `more`
/// settings added to the test's own.
fn set_up(
    more: Value,
) -> (
    TempDir,
    std::path::PathBuf,
    TestServer,
    TestClient,
    std::path::PathBuf,
) {
    set_up_with(
        more,
        "# Work\n\n- [ ] First thing\n- [ ] Second thing\n",
        &[],
    )
}

/// `set_up` with the note's own text, and other notes (a path in the
/// notes directory and its text) written before the server starts.
fn set_up_with(
    more: Value,
    text: &str,
    others: &[(&str, &str)],
) -> (
    TempDir,
    std::path::PathBuf,
    TestServer,
    TestClient,
    std::path::PathBuf,
) {
    set_up_in(more, text, others, &[])
}

/// `set_up_with`, the server started with `env` too.
fn set_up_in(
    more: Value,
    text: &str,
    others: &[(&str, &str)],
    env: &[(&str, &str)],
) -> (
    TempDir,
    std::path::PathBuf,
    TestServer,
    TestClient,
    std::path::PathBuf,
) {
    let notes = TempDir::new("sbn");
    let note = notes.path().join("Work.md");
    std::fs::write(&note, text).unwrap();
    for (rel, words) in others {
        let path = notes.path().join(rel);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, words).unwrap();
    }
    // A note with nothing left to tick, behind "More notes…".
    std::fs::write(notes.path().join("Done.md"), "# Done\n\n- [x] All of it\n").unwrap();
    // Changed long enough ago to have settled.
    std::fs::File::options()
        .write(true)
        .open(&note)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    let mut env = env.to_vec();
    env.push(("NOTES_DIR", notes.path().to_str().unwrap()));
    let server = TestServer::start_with_env(&env);
    let config = server.home.join(".config/switchboard");
    std::fs::create_dir_all(&config).unwrap();
    // Whether you're at the computer is the desktop's to say, which a test
    // can't be sure of, so it doesn't pause while you're away.
    let mut settings = json!({"notifications": false, "tips": false, "github": false, "linear": false, "pause_when_away": false});
    settings
        .as_object_mut()
        .unwrap()
        .extend(more.as_object().unwrap().clone());
    common::write_settings(&server.home, settings);
    Claude::new()
        .answer("echo \"$PWD\" >> \"$HOME/claude-ran\"")
        .install(&server.home.join("bin"));
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    git(&repo, &["branch", "team/next"]);
    let repo = repo.canonicalize().unwrap();
    std::fs::write(
        config.join("repos.json"),
        json!({ repo.join(".git").to_str().unwrap(): { "lands": "auto-merge", "tickets": "notes" } })
            .to_string(),
    )
    .unwrap();

    // Wide enough for the Autopilot view's board beside the sidebar.
    let mut client = server.attach(170, 40);
    client.wait_text("$");
    client.wait_text("M-c Claude");
    server.ok(&["new-tab", "-c", repo.to_str().unwrap()]);
    client.type_text("\x1bp");
    client.wait_text("Actions");
    client.type_text("autopilot");
    client.wait_text("Autopilot: work a note");
    client.type_text("\r");
    // Its settings box, on the note and the pane's
    // repository, which starts it with the counts as they were.
    let screen = client.wait_text("M-↵  Start");
    assert!(
        screen.iter().any(|l| l.contains("Work a note")),
        "{screen:#?}"
    );
    assert!(screen.iter().any(|l| l.contains("› Work ")), "{screen:#?}");
    assert!(screen.iter().any(|l| l.contains("› ~/repo")), "{screen:#?}");
    client.type_text("\x1b\r");
    client.wait_text("Working Work: 3 at a time, up to 5 tabs, in ~/repo");
    (notes, note, server, client, repo)
}

#[test]
fn it_has_its_own_view_in_place_of_the_line_leading_the_tabs() {
    let (_notes, _note, server, mut client, _repo) = set_up(json!({}));
    // M-p's command opened mission control on the Autopilot board, its
    // heading saying what the line said, and, once the queue is read, when
    // its ready items should be done.
    client.wait_text("WAITING ON YOU");
    let screen = client.wait_text("done by about ");
    assert!(
        screen.iter().any(|l| l.contains("AUTO Work")
            && l.contains("of 5 open · done by about ")
            && l.contains(" left · asks before landing")),
        "{screen:#?}"
    );
    client.type_text("\x1b");
    client.wait_for("mission control closed", |s| {
        !s.iter().any(|l| l.contains("WAITING ON YOU"))
    });
    // The Tabs view leads with the cards alone, the Autopilot view among
    // the views while the mode is on.
    client.type_text("\x1b ");
    client.wait_text("Autopilot");
    std::thread::sleep(Duration::from_millis(300));
    let screen = client.screen();
    assert!(!screen.iter().any(|l| l.contains("AUTO ")), "{screen:#?}");
    drop(server);
}

#[test]
fn its_command_shows_its_board_whose_menu_and_button_open_its_settings_box_whose_m_opens_the_menu()
{
    // A fourth item, which stays next up once three tabs work the rest,
    // for its menu's "Skip the next item"; waited for with them all
    // waiting and the fourth next up, so the board moves no more under the
    // keys and the click. Autopilot opens a tab every five seconds, so the
    // third opens 10 seconds after the first at the soonest.
    let (_notes, _note, server, mut client, _repo) = set_up_with(
        json!({}),
        "# Work\n\n- [ ] First thing\n- [ ] Second thing\n- [ ] Third thing\n- [ ] Fourth thing\n",
        &[],
    );
    client.wait_for_within(
        "three tabs waiting on you and the fourth item next up",
        Duration::from_secs(30),
        |s| {
            s.iter()
                .any(|l| l.contains("3 of 3 working") && l.contains("3 wait on you"))
                && s.iter().any(|l| l.contains("NEXT UP 1"))
                && s.iter().any(|l| l.contains("Fourth thing"))
                && s.iter().any(|l| l.contains("opens next"))
        },
    );
    client.type_text("\x1b");
    client.wait_for("mission control closed", |s| {
        !s.iter().any(|l| l.contains("WAITING ON YOU"))
    });
    let closed = |client: &mut TestClient| {
        client.type_text("\x1b");
        client.wait_for("the box closed", |s| {
            !s.iter().any(|l| l.contains("Autopilot · Work"))
        });
    };
    // M-p's command with the mode on shows the board and nothing over it.
    client.type_text("\x1bp");
    client.wait_text("Actions");
    client.type_text("autopilot");
    // Named for showing its board while it is on.
    client.wait_text("Autopilot: work a note: show its board for Work");
    client.type_text("\r");
    client.wait_text("WAITING ON YOU");
    std::thread::sleep(Duration::from_millis(300) * common::patience());
    let screen = client.screen();
    assert!(
        !screen.iter().any(|l| l.contains("Autopilot · Work")),
        "{screen:#?}"
    );
    // The view's menu, `m`, leads to the box.
    client.type_text("m");
    client.wait_text("Autopilot's settings");
    client.type_text("\r");
    let screen = client.wait_text("Autopilot · Work");
    for want in ["tabs working, ", "Tabs at once", "M-↵  Save", "‖ Pause"] {
        assert!(
            screen.iter().any(|l| l.contains(want)),
            "{want}: {screen:#?}"
        );
    }
    closed(&mut client);
    // So does a click on the heading's button.
    let (row, col) = client.find_cell('☰').unwrap();
    client.send(
        format!(
            "\x1b[<0;{};{}M\x1b[<0;{};{}m",
            col + 1,
            row + 1,
            col + 1,
            row + 1
        )
        .as_bytes(),
    );
    client.wait_text("Autopilot · Work");
    // Its m opens the menu, for what the box hasn't.
    client.type_text("m");
    client.wait_text("Skip the next item: Fourth thing");
    drop(server);
}

#[test]
fn the_boards_m_pauses_lands_and_stops_while_a_cards_enter_keeps_to_its_item() {
    let (_notes, _note, server, mut client, _repo) = set_up(json!({}));
    client.wait_text("WAITING ON YOU");
    // Enter on the chosen card offers only what acts on it.
    client.type_text("\r");
    let screen = client.wait_text("Skip its item");
    for gone in [
        "Pause: open no more tabs",
        "Land without asking",
        "Stop working the note",
    ] {
        assert!(
            !screen.iter().any(|l| l.contains(gone)),
            "{gone}: {screen:#?}"
        );
    }
    client.type_text("\x1b");
    client.wait_for("the card's menu closed", |s| {
        !s.iter().any(|l| l.contains("Skip its item"))
    });
    // The view's own menu changes autopilot as a whole.
    client.type_text("m");
    let screen = client.wait_text("Pause: open no more tabs for now");
    for want in [
        "Autopilot's settings",
        "Land without asking",
        "Stop working the note",
    ] {
        assert!(
            screen.iter().any(|l| l.contains(want)),
            "{want}: {screen:#?}"
        );
    }
    client.type_text("\x1b[B\r");
    wait("paused", &server, || mode(&server)["paused"] == true);
    drop(server);
}

#[test]
fn a_blocked_cards_enter_goes_to_the_tab_working_the_item_it_waits_on() {
    let (_notes, _note, server, mut client, _repo) = set_up_with(
        json!({}),
        "# Work\n\n- [ ] First thing\n- [ ] Second thing\n  After: First thing\n",
        &[],
    );
    // The second item waits on the first, whose tab opened: it stands in
    // the Blocked column, the leftmost with a card, naming that item.
    client.wait_text("BLOCKED");
    let on_its_card = |s: &[String]| {
        s.iter().any(|l| l.contains("○ blocked "))
            && s.iter().any(|l| l.contains("Blocked: opens once the item"))
    };
    let deadline = common::deadline(Duration::from_secs(40));
    while !on_its_card(&client.screen()) {
        assert!(Instant::now() < deadline, "{:#?}", client.screen());
        client.type_text("h");
        std::thread::sleep(Duration::from_millis(250));
    }
    let screen = client.screen();
    assert!(
        screen
            .windows(2)
            .any(|w| w[0].contains("First thing") && w[1].contains("tab ")),
        "the pane says where what it waits on stands: {screen:#?}"
    );
    // Enter's first choice goes to the tab working the item it waits on.
    client.type_text("\r");
    let screen = client.wait_text(": First thing");
    assert!(
        screen
            .iter()
            .any(|l| l.contains("Go to tab") && l.contains(": First thing")),
        "{screen:#?}"
    );
    client.type_text("\r");
    wait("its tab in front", &server, || {
        opened(&server)
            .iter()
            .any(|t| t["options"]["@autopilot_item"] == "First thing" && t["current"] == true)
    });
    drop(server);
}

#[test]
fn the_boards_side_panel_shows_the_chosen_items_plan_under_its_stages() {
    let (notes, note, server, mut client, _repo) = set_up(json!({}));
    client.wait_text("WAITING ON YOU");
    // The first item's plan, in the plans folder beside the note, linked
    // under it; the second item links none.
    std::fs::create_dir_all(notes.path().join("Plans")).unwrap();
    std::fs::write(
        notes.path().join("Plans/Plan - First thing.md"),
        "# Plan - First thing\n\nItem: \"First thing\"\n\n## Today\n\nNothing shows the plan.\n\n## Steps\n\n1. Draw it beside the board.\n",
    )
    .unwrap();
    let text = std::fs::read_to_string(&note).unwrap();
    std::fs::write(
        &note,
        text.replace(
            "- [ ] First thing\n",
            "- [ ] First thing\n  Plan: [[Plan - First thing]]\n",
        ),
    )
    .unwrap();
    // Wide enough for the pane beside the board's columns.
    client.resize(230, 40);
    // The item's card has its stages only once its tab has opened: before,
    // it is under Next up, with none.
    wait("a tab for the first item", &server, || {
        opened(&server)
            .iter()
            .any(|t| t["options"]["@autopilot_item"] == "First thing")
    });
    // Down and up the board's cards until the pane beside it says `text`,
    // under the card's stages for the first item's plan.
    let mut seek = |text: &str| {
        let deadline = common::deadline(Duration::from_secs(40));
        let mut step = 0;
        loop {
            let screen = client.screen();
            let has = |t: &str| screen.iter().any(|l| l.contains(t));
            if has(text) && (text != "Plan - First thing" || has("leak check")) {
                return screen;
            }
            assert!(Instant::now() < deadline, "{text} never shown: {screen:#?}");
            client.type_text(if (step / 2) % 2 == 0 { "j" } else { "k" });
            step += 1;
            std::thread::sleep(Duration::from_millis(250));
        }
    };
    let screen = seek("Plan - First thing");
    let line_of = |s: &str| {
        screen
            .iter()
            .position(|l| l.contains(s))
            .unwrap_or_else(|| panic!("{s} in {screen:#?}"))
    };
    // Under the card's stages, without the plan's own heading and Item line.
    assert!(line_of("leak check") < line_of("Plan - First thing"));
    assert!(line_of("Plan - First thing") < line_of("Nothing shows the plan."));
    assert!(line_of("Nothing shows the plan.") < line_of("1. Draw it beside the board."));
    assert!(
        !screen.iter().any(|l| l.contains("Item: \"First thing\"")),
        "{screen:#?}"
    );
    // A card whose item links no plan says so.
    seek("No plan");
    drop(server);
}

#[test]
fn turning_it_on_opens_a_tab_for_the_notes_next_item_then_the_next_until_none_is_left() {
    let (notes, note, server, mut client, repo) = set_up(json!({}));
    client.wait_text("AUTO Work");

    let mode: Value = serde_json::from_str(
        &std::fs::read_to_string(server.state.join("autopilot.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(mode["on"], true);
    assert_eq!(mode["note"], "Work.md");
    assert_eq!(mode["repo"], repo.to_str().unwrap());
    assert_eq!(
        (mode["slots"].clone(), mode["cap"].clone()),
        (json!(3), json!(5))
    );
    // The note by its stable ID too, which it was given as the mode was set
    // up, so a rename anywhere is followed.
    let note_id = switchboard::notes::id::of_file(&note).expect("the note given an ID");
    assert_eq!(mode["noteId"], note_id.as_str());

    wait("a tab for the first item", &server, || {
        opened(&server)
            .iter()
            .any(|t| t["options"]["@autopilot_item"] == "First thing")
    });
    let first = opened(&server).remove(0);
    assert_eq!(first["options"]["@tab_name"], "First thing");
    assert_eq!(first["options"]["@tab_note"], "Work.md");
    assert_eq!(
        first["options"]["@autopilot_note"],
        note_id.as_str(),
        "its item held in its own note alone"
    );
    assert_eq!(first["current"], false, "opened in the background");
    let tree = repo.join(".claude/worktrees/note-first-thing");
    wait("Claude in the item's worktree", &server, || {
        std::fs::read_to_string(server.home.join("claude-ran"))
            .is_ok_and(|t| t.lines().any(|l| Path::new(l) == tree))
    });
    wait("the tab marked as in its worktree", &server, || {
        opened(&server)
            .iter()
            .any(|t| t["options"]["@autopilot_in"] == "1")
    });

    wait("a tab for the next item", &server, || {
        opened(&server)
            .iter()
            .any(|t| t["options"]["@autopilot_item"] == "Second thing")
    });
    // Cut short on the line beside the way it lands by.
    client.wait_text("nothing mo");
    assert_eq!(opened(&server).len(), 2, "one tab an item, each once");
    let mode: Value = serde_json::from_str(
        &std::fs::read_to_string(server.state.join("autopilot.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        mode["said"], "",
        "with its tabs still open, no notification says it has stopped"
    );

    // Its menu's "Land without asking", after a yes naming what it skips
    // and keeps: its tabs not landed yet are marked, and its board says so.
    // Mission control is open still on its board, whose own menu is m's.
    client.type_text("m");
    client.wait_text("Land without asking");
    client.type_text("/Land without\r");
    let screen = client.wait_text("without asking to push?");
    assert!(
        screen
            .iter()
            .any(|l| l.contains("Kept: two clean review rounds of the change")),
        "{}",
        screen.join("\n")
    );
    client.type_text("\r");
    wait("its tabs marked to land without asking", &server, || {
        std::fs::read_to_string(server.state.join("autopilot.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .is_some_and(|m| m["landWithoutAsking"] == true)
            && opened(&server).iter().all(|t| t["options"]["@land"] == "1")
    });
    client.wait_text("auto-merge · without asking");

    // Its menu's "Hands-free", after a yes naming what it decides and what
    // still stops: its tabs are marked, and its line says so.
    client.type_text("m");
    client.wait_text("Hands-free: decide for me");
    client.type_text("/Hands-free\r");
    let screen = client.wait_text("decide for you, hands-free?");
    assert!(
        screen
            .iter()
            .any(|l| l.contains("Still asked: what your rules or a skill say")),
        "{}",
        screen.join("\n")
    );
    client.type_text("\r");
    wait("its tabs marked hands-free", &server, || {
        std::fs::read_to_string(server.state.join("autopilot.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .is_some_and(|m| m["handsFree"] == true && m["landWithoutAsking"] == true)
            && opened(&server)
                .iter()
                .all(|t| t["options"]["@autopilot_handsfree"] == "1")
    });
    client.wait_text("hands-free");

    // Renamed outside Notes: followed by its ID, its new path kept.
    std::fs::create_dir_all(notes.path().join("Projects")).unwrap();
    std::fs::rename(&note, notes.path().join("Projects/Renamed.md")).unwrap();
    wait("the note followed to its new path", &server, || {
        std::fs::read_to_string(server.state.join("autopilot.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .is_some_and(|m| m["note"] == "Projects/Renamed.md" && m["noteId"] == note_id.as_str())
    });
}

#[test]
fn m_e_in_its_tab_shows_the_items_plan_until_you_choose_the_tabs_note() {
    let plan = "Plans/Plan - First thing.md";
    let (notes, _note, server, mut client, _repo) = set_up_with(
        json!({}),
        "# Work\n\n- [ ] First thing\n  Plan: [[Plan - First thing]]\n- [ ] Second thing\n",
        &[
            (plan, "# Plan - First thing\n\n## Steps\n\n1. Do it.\n"),
            ("Other.md", "# Other\n"),
        ],
    );
    let tab_of = |item: &str| {
        opened(&server)
            .into_iter()
            .find(|t| t["options"]["@autopilot_item"] == item)
    };
    wait("the first item's tab, its plan found", &server, || {
        tab_of("First thing").is_some_and(|t| t["options"]["@tab_plan_note"] == plan)
    });
    let tab = tab_of("First thing").unwrap()["id"]
        .as_str()
        .unwrap()
        .to_string();
    let last = || {
        std::fs::read_to_string(notes.path().join(".notes.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .and_then(|m| m["last"].as_str().map(str::to_string))
    };
    // Mission control, opened as the mode was set up, closed first.
    client.type_text("\x1b");
    server.ok(&["select-tab", "-t", &tab]);
    client.type_text("\x1be");
    wait("Notes opening on the item's plan", &server, || {
        last().as_deref() == Some(plan)
    });
    // The app up and showing it, so it hears the next note it is told of.
    client.wait_text("1. Do it.");

    // Another note chosen as the tab's outranks the plan.
    server.ok(&["press", "choose-tab-note"]);
    client.wait_text("Which note is this tab's?");
    client.type_text("Other\r");
    wait("the note you chose linked", &server, || {
        tab_of("First thing").is_some_and(|t| t["options"]["@tab_note_by_you"] == "Other.md")
    });
    wait("Notes showing it", &server, || {
        last().as_deref() == Some("Other.md")
    });
}

#[test]
fn m_e_in_a_new_tab_asks_for_its_note_while_autopilot_works_one() {
    let (_notes, _note, server, mut client, _repo) = set_up_with(
        json!({}),
        "# Work\n\n- [ ] First thing\n",
        &[("Other.md", "# Other\n")],
    );
    wait("autopilot's tab", &server, || !opened(&server).is_empty());
    // Mission control, opened as the mode was set up, closed first.
    client.type_text("\x1b");
    server.ok(&["new-tab"]);
    client.type_text("\x1be");
    client.wait_text("Which note is this tab's?");
}

/// A Claude Code hook in `pane`, as its Claude would send it.
fn hook(server: &TestServer, pane: &str, event: &str) {
    use std::io::Write;
    let mut child = Command::new(common::BIN)
        .args(["hook", event])
        .env("HOME", &server.home)
        .env("SWITCHBOARD_STATE_DIR", &server.state)
        .env("SWITCHBOARD", server.socket())
        .env("SWITCHBOARD_PANE", pane)
        .env_remove("SWITCHBOARD_SETTINGS")
        .env_remove("TMUX")
        .env_remove("TMUX_PANE")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let _ = child.stdin.take().unwrap().write_all(b"{}");
    assert!(child.wait().unwrap().success(), "hook {event}");
}

#[test]
fn a_landed_item_stays_under_landed_once_its_tab_is_yours_and_once_it_is_closed() {
    let (_notes, _note, server, mut client, repo) = set_up(json!({}));
    client.wait_text("WAITING ON YOU");
    let first = |server: &TestServer| {
        opened(server)
            .into_iter()
            .find(|t| t["options"]["@autopilot_item"] == "First thing")
    };
    wait("the first item's tab in its worktree", &server, || {
        first(&server).is_some_and(|t| t["options"]["@autopilot_in"] == "1")
    });
    let tab = first(&server).unwrap();
    let tab_id = tab["id"].as_str().unwrap().to_string();
    let pane = tab["panes"][0]["id"].as_str().unwrap().to_string();

    // queue-and-clean hands the tab back to the main clone once it lands.
    server.ok(&[
        "respawn-pane",
        "-k",
        "-t",
        &pane,
        "-c",
        repo.to_str().unwrap(),
    ]);
    wait("the tab marked landed", &server, || {
        first(&server).is_some_and(|t| t["options"]["@autopilot_left"].is_string())
    });
    client.wait_text("landed, back");
    let mode: Value = serde_json::from_str(
        &std::fs::read_to_string(server.state.join("autopilot.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(mode["landed"][0]["item"], "First thing", "{mode}");

    // A prompt typed in it since makes it yours: it keeps its item, and the
    // board keeps it under Landed.
    // Its Claude, resumed in the pane, is known by its session file.
    let pid = first(&server).unwrap()["panes"][0]["pid"].as_u64().unwrap();
    let sessions = server.home.join(".claude/sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(
        sessions.join(format!("{pid}.json")),
        json!({ "pid": pid, "entrypoint": "cli", "sessionId": "s-1" }).to_string(),
    )
    .unwrap();
    std::thread::sleep(Duration::from_millis(1100));
    hook(&server, &pane, "UserPromptSubmit");
    wait("the tab made yours", &server, || {
        first(&server).is_some_and(|t| t["options"]["@autopilot_yours"] == "1")
    });
    let tab = first(&server).unwrap();
    assert!(tab["options"]["@land"].is_null());
    std::thread::sleep(Duration::from_millis(500));
    let screen = client.screen();
    assert!(
        screen.iter().any(|l| l.contains("landed, back")),
        "{screen:#?}"
    );

    // Closed, its landing is listed still, with the commit it landed.
    let head = switchboard::worktree::git_isolated(&repo)
        .args(["rev-parse", "--short=7", "HEAD"])
        .output()
        .unwrap();
    assert!(head.status.success(), "git rev-parse HEAD");
    let landed = format!("landed {}", String::from_utf8_lossy(&head.stdout).trim());
    server.ok(&["kill-tab", "-t", &tab_id]);
    let screen = client.wait_text("✓ closed ");
    assert!(
        screen.iter().any(|l| l.contains("First thing"))
            && screen.iter().any(|l| l.contains(&landed)),
        "{screen:#?}"
    );
}

// The macOS app keeps its tab on the screen while another app has the focus,
// where a terminal has it in front too.
#[test]
fn a_landed_tab_the_app_shows_without_the_focus_closes_only_once_left() {
    let (_notes, _note, server, mut client, repo) = set_up(json!({ "autopilot_close": "seen" }));
    client.wait_text("WAITING ON YOU");
    let first = || {
        opened(&server)
            .into_iter()
            .find(|t| t["options"]["@autopilot_item"] == "First thing")
    };
    wait("the first item's tab in its worktree", &server, || {
        first().is_some_and(|t| t["options"]["@autopilot_in"] == "1")
    });
    let tab = first().unwrap();
    let id = tab["id"].as_str().unwrap().parse().unwrap();
    let pane = tab["panes"][0]["id"].as_str().unwrap().to_string();
    let mut native = crate::native::NativeClient::attach(&server, 120, 30);
    native.wait("the tabs", |c| c.tab.is_some() && c.tabs.len() > 1);
    let own = native.tab.unwrap();
    native.go(id);
    server.ok(&[
        "respawn-pane",
        "-k",
        "-t",
        &pane,
        "-c",
        repo.to_str().unwrap(),
    ]);
    wait("the tab marked seen", &server, || {
        first().is_none_or(|t| t["options"]["@autopilot_seen"] == "1")
    });
    // Some of autopilot's looks later.
    std::thread::sleep(Duration::from_secs(4) * common::patience());
    assert!(first().is_some(), "still on the screen");
    native.go(own);
    wait("the tab left closed", &server, || first().is_none());
}

// With "Notify when autopilot lands" off, as it starts, a landed tab closed
// before you saw it is kept in the notifications' history as dismissed, out
// of autopilot.json's closed ones and never in the sidebar.
#[test]
fn a_landed_tab_closed_unseen_stays_out_of_the_sidebar_with_its_notifications_off() {
    let (_notes, _note, server, mut client, repo) = set_up(json!({ "autopilot_close": "now" }));
    client.wait_text("WAITING ON YOU");
    let first = |server: &TestServer| {
        opened(server)
            .into_iter()
            .find(|t| t["options"]["@autopilot_item"] == "First thing")
    };
    wait("the first item's tab in its worktree", &server, || {
        first(&server).is_some_and(|t| t["options"]["@autopilot_in"] == "1")
    });
    let pane = first(&server).unwrap()["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    server.ok(&[
        "respawn-pane",
        "-k",
        "-t",
        &pane,
        "-c",
        repo.to_str().unwrap(),
    ]);
    wait("the landed tab closed", &server, || {
        first(&server).is_none()
    });
    let history = server.state.join("notifications");
    let dismissed = || {
        std::fs::read_dir(&history)
            .ok()
            .into_iter()
            .flatten()
            .any(|day| {
                let Ok(text) = std::fs::read_to_string(day.unwrap().path()) else {
                    return false;
                };
                let entries: Value = serde_json::from_str(&text).unwrap_or_default();
                entries
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|e| e["source"] == "landed" && e["sidebar"] == "dismissed")
            })
    };
    wait("the closed tab kept as dismissed", &server, dismissed);
    assert_eq!(mode(&server)["closed"], json!([]), "put away");
    let screen = client.screen();
    assert!(
        !screen.iter().any(|l| l.contains("Closed First thing")),
        "{screen:#?}"
    );
}

/// What autopilot.json holds now.
fn mode(server: &TestServer) -> Value {
    serde_json::from_str(&std::fs::read_to_string(server.state.join("autopilot.json")).unwrap())
        .unwrap()
}

/// Its settings box opened with `m` on the board, the focus moved `tabs`
/// fields on from the note.
/// Its settings box opened from the board's own menu (`m`).
fn settings_box(client: &mut TestClient) {
    client.type_text("m");
    client.wait_text("Autopilot's settings");
    client.type_text("\r");
    client.wait_text("Autopilot · Work");
}

fn open_box(client: &mut TestClient, tabs: usize) {
    settings_box(client);
    client.type_text(&"\t".repeat(tabs));
    std::thread::sleep(Duration::from_millis(100));
}

#[test]
fn its_settings_box_saves_what_changed_at_once_and_asks_before_leaving_changes() {
    let (_notes, _note, server, mut client, _repo) = set_up(json!({}));
    client.wait_text("☰ Menu");
    let before = mode(&server);

    // + on Tabs at once, then M-↵: that count alone written.
    open_box(&mut client, 2);
    client.type_text("+");
    client.wait_text(" −  4  + ");
    client.type_text("\x1b\r");
    client.wait_text("Autopilot: 4 tabs at once");
    let now = mode(&server);
    assert_eq!(now["slots"], 4);
    for kept in ["note", "noteId", "cap", "spendLimit", "repo", "on"] {
        assert_eq!(now[kept], before[kept], "{kept} kept");
    }

    // A change left with Esc is asked about, and not written.
    open_box(&mut client, 2);
    client.type_text("+");
    client.wait_text(" −  5  + ");
    client.type_text("\x1b");
    client.wait_text("Leave without saving your changes? [Y/n]");
    client.type_text("\r");
    client.wait_for("the box closed", |s| {
        !s.iter().any(|l| l.contains("Autopilot · Work"))
    });
    assert_eq!(mode(&server)["slots"], 4);

    // A new spend limit takes back what it said of the old one.
    let mut said = mode(&server);
    said["said"] = json!("Stopped opening tabs: today's Claude spend passed $5");
    said["skipped"] = json!([{ "note": said["noteId"], "text": "Second thing" }]);
    std::fs::write(server.state.join("autopilot.json"), said.to_string()).unwrap();
    open_box(&mut client, 4);
    client.type_text("20");
    client.wait_text("› 20");
    client.type_text("\x1b\r");
    client.wait_text("Autopilot: spend limit $20 a day");
    let now = mode(&server);
    assert_eq!(now["spendLimit"], 20.0);
    assert_eq!(now["said"], "", "what it said of the limit passed goes");

    // The weekly limit's stepper: off, then 50 and up by fives.
    open_box(&mut client, 5);
    client.type_text("++");
    client.wait_text(" − 55  + ");
    client.type_text("\x1b\r");
    client.wait_text("Autopilot: weekly limit 55%");
    assert_eq!(mode(&server)["weeklyLimit"], 55);

    // u on a skipped item takes it back.
    settings_box(&mut client);
    let screen = client.wait_text("skipped by you");
    assert!(
        screen.iter().any(|l| l.contains("Second thing")),
        "{screen:#?}"
    );
    // Back from the note: Cancel, More, Stop, Pause, Save, the item.
    client.type_text(&"\x1b[Z".repeat(6));
    std::thread::sleep(Duration::from_millis(200));
    client.type_text("u");
    client.type_text("\x1b\r");
    client.wait_text("back in line: Second thing");
    assert_eq!(mode(&server)["skipped"], json!([]));

    // Land without asking, after its question.
    open_box(&mut client, 7);
    client.type_text(" \x1b\r");
    let screen = client.wait_text("without asking to push?");
    assert!(
        screen
            .iter()
            .any(|l| l.contains("Kept: two clean review rounds of the change")),
        "{screen:#?}"
    );
    client.type_text("\r");
    client.wait_text("Autopilot: land without asking on");
    assert_eq!(mode(&server)["landWithoutAsking"], true);

    // p pauses at once.
    settings_box(&mut client);
    client.type_text("p");
    client.wait_text("Paused");
    assert_eq!(mode(&server)["paused"], true);
}

/// What the stand-in claude was last started with, a line an argument.
fn claude_args(home: &Path) -> String {
    std::fs::read_to_string(home.join("claude-args")).unwrap_or_default()
}

/// The settings the stand-in Claude was last given with `--settings`,
/// checked to be passed once; `Null` for none.
fn claude_settings(home: &Path) -> Value {
    let args = claude_args(home);
    let lines: Vec<&str> = args.lines().collect();
    let given: Vec<usize> = (0..lines.len())
        .filter(|&i| lines[i] == "--settings")
        .collect();
    match given.as_slice() {
        [] => Value::Null,
        [at] => serde_json::from_str(lines[at + 1]).expect("JSON settings"),
        _ => panic!("--settings passed more than once: {args}"),
    }
}

/// Switchboard's statusline, as `--settings` gives it in a pane.
fn statusline() -> Value {
    json!({ "type": "command", "command": "switchboard statusline" })
}

/// `wt --item <line>` on the note "Work", through its shell function as a
/// tab runs it, in `repo`, from the pane given (none, outside a pane).
fn wt(server: &TestServer, notes: &Path, repo: &Path, pane: Option<&str>, more: &[&str]) {
    let out = wt_output(server, notes, repo, pane, more);
    assert!(
        out.status.success(),
        "wt {more:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// What `wt` gives, as above, succeeding or not.
fn wt_output(
    server: &TestServer,
    notes: &Path,
    repo: &Path,
    pane: Option<&str>,
    more: &[&str],
) -> std::process::Output {
    let path = std::env::var("PATH").unwrap_or_default();
    let mut cmd = Command::new("bash");
    cmd.args([
        "-c",
        &format!(
            "eval \"$('{}' worktree-from-ticket init bash)\"; wt \"$@\"",
            common::BIN
        ),
        "wt",
        "--note",
        "Work",
    ])
    .args(more)
    .current_dir(repo)
    .env("HOME", &server.home)
    .env(
        "PATH",
        format!("{}:{path}", server.home.join("bin").display()),
    )
    // The test's own Claude Code policy, never the computer's.
    .env(
        "SWITCHBOARD_CLAUDE_MANAGED_SETTINGS",
        server.home.join("managed-settings.json"),
    )
    .env("SWITCHBOARD_STATE_DIR", &server.state)
    .env("NOTES_DIR", notes)
    // The assets compiled in, never the checkout's, as the test server's.
    .env("SWITCHBOARD_CHECKOUT", "")
    .env("SWITCHBOARD_MAIN_CLONE", "")
    .env("GIT_CONFIG_NOSYSTEM", "1")
    .env("GIT_CONFIG_GLOBAL", "/dev/null")
    // No repository of the caller's, as `git_isolated` leaves out.
    .env_remove("GIT_CONFIG")
    .env_remove("GIT_DIR")
    .env_remove("GIT_WORK_TREE")
    .env_remove("GIT_INDEX_FILE")
    .env_remove("GIT_COMMON_DIR")
    .env_remove("GIT_OBJECT_DIRECTORY")
    .env_remove("GIT_ALTERNATE_OBJECT_DIRECTORIES")
    .env("SWITCHBOARD_FETCH_RETRY_MS", "0")
    .env_remove("SWITCHBOARD")
    .env_remove("SWITCHBOARD_PANE")
    .env_remove("SWITCHBOARD_SETTINGS")
    .env_remove("CLAUDE_CODE_PLUGIN_DIRS")
    .env_remove("WT_PROMPT")
    .env_remove("WT_NOTE");
    if let Some(pane) = pane {
        cmd.env("SWITCHBOARD", server.socket())
            .env("SWITCHBOARD_PANE", pane);
    }
    cmd.output().unwrap()
}

#[test]
fn an_item_wt_refuses_in_its_tab_is_skipped_with_why_and_the_tab_closed() {
    let notes = TempDir::new("sbn");
    std::fs::write(notes.path().join("Work.md"), "# Work\n\n- [ ] Taken\n").unwrap();
    let server = TestServer::start_with_env(&[("NOTES_DIR", notes.path().to_str().unwrap())]);
    common::write_settings(
        &server.home,
        json!({"notifications": false, "tips": false, "github": false, "linear": false}),
    );
    Claude::new().install(&server.home.join("bin"));
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    // The item's branch claimed by other words.
    git(
        &repo,
        &[
            "config",
            "branch.note/taken.wtnItem",
            "n-0123456789ab: Taken!",
        ],
    );
    let repo = repo.canonicalize().unwrap();

    let mut client = server.attach(100, 30);
    client.wait_text("$");
    server.ok(&["new-tab", "-c", repo.to_str().unwrap()]);
    let tab = server.list()["sessions"][0]["tabs"][1].clone();
    let id = tab["id"].as_str().unwrap().to_string();
    let pane = tab["panes"][0]["id"].as_str().unwrap().to_string();
    for (option, value) in [
        ("@autopilot", "1"),
        ("@autopilot_item", "Taken"),
        ("@autopilot_note", "n-ffffffffffff"),
    ] {
        server.ok(&["set", "-t", &id, option, value]);
    }
    let out = wt_output(&server, notes.path(), &repo, Some(&pane), &["--item", "3"]);
    assert!(!out.status.success());

    wait("the tab closed", &server, || opened(&server).is_empty());
    let mode = mode(&server);
    assert_eq!(
        mode["skipped"],
        json!([{ "note": "n-ffffffffffff", "text": "Taken" }]),
        "the item skipped in its note"
    );
    let said = mode["said"].as_str().unwrap();
    assert!(
        said.starts_with(
            "Skipped Taken: wt refused it, note/taken is for another item: \"Taken!\""
        ),
        "{said}"
    );
}

#[test]
fn a_tab_that_finds_its_item_a_duplicate_has_it_skipped_with_that_reason() {
    let notes = TempDir::new("sbn");
    std::fs::write(notes.path().join("Work.md"), "# Work\n\n- [ ] Again\n").unwrap();
    let server = TestServer::start_with_env(&[("NOTES_DIR", notes.path().to_str().unwrap())]);
    common::write_settings(
        &server.home,
        json!({"notifications": false, "tips": false, "github": false, "linear": false}),
    );
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    server.ok(&["new-tab"]);
    let tab = server.list()["sessions"][0]["tabs"][1].clone();
    let id = tab["id"].as_str().unwrap().to_string();
    let pane = tab["panes"][0]["id"].as_str().unwrap().to_string();
    for (option, value) in [
        ("@autopilot", "1"),
        ("@autopilot_item", "Again"),
        ("@autopilot_note", "n-ffffffffffff"),
    ] {
        server.ok(&["set", "-t", &id, option, value]);
    }
    // As its Claude runs it from its pane, told to by its first prompt;
    // `switchboard set` typed there may not set the mark.
    let run = |args: &[&str]| {
        Command::new(common::BIN)
            .args(args)
            .env("HOME", &server.home)
            .env("SWITCHBOARD", server.socket())
            .env("SWITCHBOARD_PANE", &pane)
            .env("SWITCHBOARD_STATE_DIR", &server.state)
            .output()
            .unwrap()
    };
    let set = run(&["set", "@autopilot_refused", "Duplicate of x"]);
    assert!(!set.status.success(), "set typed in a pane is refused");
    let out = run(&["autopilot-duplicate", "tab 3, \"Once\""]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    wait("the tab closed", &server, || opened(&server).is_empty());
    let mode = mode(&server);
    assert_eq!(
        mode["skipped"],
        json!([{ "note": "n-ffffffffffff", "text": "Again" }])
    );
    let said = mode["said"].as_str().unwrap();
    assert!(
        said.starts_with("Skipped Again: Duplicate of tab 3, \"Once\""),
        "{said}"
    );
}

#[test]
fn a_tab_whose_start_failed_is_closed_its_item_left_in_line_and_the_third_failure_in_an_hour_skips_it()
 {
    let notes = TempDir::new("sbn");
    std::fs::write(notes.path().join("Work.md"), "# Work\n\n- [ ] Offline\n").unwrap();
    let server = TestServer::start_with_env(&[("NOTES_DIR", notes.path().to_str().unwrap())]);
    common::write_settings(
        &server.home,
        json!({"notifications": false, "tips": false, "github": false, "linear": false}),
    );
    Claude::new().install(&server.home.join("bin"));
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    // An origin that can't be reached, never fetched.
    let gone = server.home.join("gone.git");
    git(&repo, &["remote", "add", "origin", gone.to_str().unwrap()]);
    let repo = repo.canonicalize().unwrap();

    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let open_tab = |n: usize| {
        server.ok(&["new-tab", "-c", repo.to_str().unwrap()]);
        let tab = server.list()["sessions"][0]["tabs"][n].clone();
        let id = tab["id"].as_str().unwrap().to_string();
        for (option, value) in [
            ("@autopilot", "1"),
            ("@autopilot_item", "Offline"),
            ("@autopilot_note", "n-ffffffffffff"),
        ] {
            server.ok(&["set", "-t", &id, option, value]);
        }
        (id, tab["panes"][0]["id"].as_str().unwrap().to_string())
    };
    let (_, pane) = open_tab(1);
    let out = wt_output(&server, notes.path(), &repo, Some(&pane), &["--item", "3"]);
    assert!(!out.status.success());
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        said.matches("Fetching origin's main again").count(),
        2,
        "tried twice more: {said}"
    );

    wait("the tab closed", &server, || opened(&server).is_empty());
    let kept = std::fs::read_to_string(server.state.join("autopilot.json")).unwrap_or_default();
    assert!(
        !kept.contains("Offline"),
        "a first failure leaves the item in line: {kept}"
    );

    // Two more failures within the hour, marked as wt marks them.
    for _ in 0..2 {
        let (id, _) = open_tab(1);
        server.ok(&[
            "set",
            "-t",
            &id,
            "@autopilot_failed",
            "couldn't fetch origin's main",
        ]);
        wait("the tab closed", &server, || opened(&server).is_empty());
    }
    let mode = mode(&server);
    assert_eq!(
        mode["skipped"],
        json!([{ "note": "n-ffffffffffff", "text": "Offline" }]),
        "the third failure in an hour skips it"
    );
    let said = mode["said"].as_str().unwrap();
    assert!(
        said.starts_with(
            "Skipped Offline: its start failed 3 times in an hour, couldn't fetch origin's main"
        ),
        "{said}"
    );
}

/// An issue's start that fails three times in an hour is skipped as a note
/// item's is, claimed or not, with nothing written on GitHub.
#[test]
fn an_issue_whose_start_failed_three_times_is_skipped_on_this_computer_alone() {
    let notes = TempDir::new("sbn");
    let server = TestServer::start_with_env(&[("NOTES_DIR", notes.path().to_str().unwrap())]);
    common::write_settings(
        &server.home,
        json!({"notifications": false, "tips": false, "github": false, "linear": false}),
    );
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let item = "acme/widgets#12: Make the widget blue";
    for _ in 0..3 {
        server.ok(&["new-tab"]);
        let tab = server.list()["sessions"][0]["tabs"][1].clone();
        let id = tab["id"].as_str().unwrap().to_string();
        for (option, value) in [
            ("@autopilot", "1"),
            ("@autopilot_item", item),
            ("@autopilot_note", "n-ffffffffffff"),
            ("@autopilot_issue", "acme/widgets#12"),
            ("@autopilot_failed", "GitHub didn't answer"),
        ] {
            server.ok(&["set", "-t", &id, option, value]);
        }
        wait("the tab closed", &server, || opened(&server).is_empty());
    }
    let mode = mode(&server);
    assert_eq!(
        mode["skipped"],
        json!([{ "note": "n-ffffffffffff", "text": item }]),
        "the third failure in an hour skips it"
    );
    assert!(
        mode["said"].as_str().unwrap().starts_with(&format!(
            "Skipped {item}: its start failed 3 times in an hour"
        )),
        "{mode}"
    );
}

#[test]
fn wt_and_its_claude_function_start_claude_with_the_statusline_in_a_pane() {
    let notes = TempDir::new("sbn");
    std::fs::write(
        notes.path().join("Work.md"),
        "# Work\n\n- [ ] One\n- [ ] Two\n- [ ] Three\n- [ ] Four\n- [ ] Five\n- [ ] Six\n",
    )
    .unwrap();
    let server = TestServer::start_with_env(&[("NOTES_DIR", notes.path().to_str().unwrap())]);
    let config = server.home.join(".config/switchboard");
    std::fs::create_dir_all(&config).unwrap();
    let quiet = json!({"notifications": false, "tips": false, "github": false, "linear": false});
    common::write_settings(&server.home, quiet.clone());
    Claude::new()
        .answer("printf '%s\\n' \"$@\" > \"$HOME/claude-args\"")
        .install(&server.home.join("bin"));
    let origin = server.home.join("origin.git");
    std::fs::create_dir_all(&origin).unwrap();
    git(&origin, &["init", "-q", "--bare"]);
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    git(
        &repo,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&repo, &["push", "-q", "origin", "main"]);
    git(&repo, &["fetch", "-q", "origin"]);
    let repo = repo.canonicalize().unwrap();
    std::fs::write(
        config.join("repos.json"),
        json!({ repo.join(".git").to_str().unwrap(): { "lands": "auto-merge", "tickets": "notes" } })
            .to_string(),
    )
    .unwrap();

    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let tab = server.list()["sessions"][0]["tabs"][0].clone();
    let pane = tab["panes"][0]["id"].as_str().unwrap().to_string();
    // In a pane, Switchboard's statusline in the one `--settings` Claude
    // Code takes.
    let just_statusline = json!({ "statusLine": statusline() });

    // `wt` in a pane, and a run outside any pane: none there.
    wt(&server, notes.path(), &repo, Some(&pane), &["--item", "3"]);
    assert_eq!(claude_settings(&server.home), just_statusline);
    assert!(claude_args(&server.home).contains("\nWork on this checklist item"));
    wt(&server, notes.path(), &repo, None, &["--item", "4"]);
    assert!(
        !claude_args(&server.home).contains("--settings"),
        "none outside a pane"
    );
    let mut off = quiet;

    // The `claude` function `wt`'s init defines, started alone in a pane:
    // the statusline by the flag, merged into a `--settings` of the
    // start's own given as JSON, since Claude Code takes one, and a
    // settings file's path left as it is.
    let claude = |args: &[&str]| {
        let script = format!(
            "eval \"$('{}' worktree-from-ticket init bash)\"; claude \"$@\"",
            common::BIN
        );
        let path = std::env::var("PATH").unwrap_or_default();
        let out = Command::new("bash")
            .args(["-c", &script, "claude"])
            .args(args)
            .current_dir(&repo)
            .env("HOME", &server.home)
            .env(
                "PATH",
                format!("{}:{path}", server.home.join("bin").display()),
            )
            .env(
                "SWITCHBOARD_CLAUDE_MANAGED_SETTINGS",
                server.home.join("managed-settings.json"),
            )
            .env("SWITCHBOARD_STATE_DIR", &server.state)
            .env("SWITCHBOARD_CHECKOUT", "")
            .env("SWITCHBOARD_MAIN_CLONE", "")
            .env("SWITCHBOARD", server.socket())
            .env("SWITCHBOARD_PANE", &pane)
            .env_remove("SWITCHBOARD_SETTINGS")
            .env_remove("CLAUDE_CODE_PLUGIN_DIRS")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    };
    claude(&["hi"]);
    assert_eq!(claude_settings(&server.home), just_statusline);
    assert!(claude_args(&server.home).ends_with("\nhi\n"));
    claude(&["--settings", "{\"model\":\"haiku\"}", "hi"]);
    assert_eq!(
        claude_settings(&server.home),
        json!({ "model": "haiku", "statusLine": statusline() })
    );
    claude(&["--settings={\"model\":\"haiku\"}", "hi"]);
    assert!(
        claude_args(&server.home).starts_with("--settings={"),
        "{}",
        claude_args(&server.home)
    );
    assert!(claude_args(&server.home).contains("switchboard statusline"));
    claude(&["--settings", "mine.json", "hi"]);
    assert!(claude_args(&server.home).starts_with("--settings\nmine.json\nhi\n"));

    // With Settings' pane statusline off, the person's own: no flag.
    off["pane_statusline"] = json!(false);
    common::write_settings(&server.home, off);
    claude(&["hi"]);
    assert_eq!(claude_settings(&server.home), Value::Null);
    wt(&server, notes.path(), &repo, Some(&pane), &["--item", "3"]);
    let args = claude_args(&server.home);
    assert!(args.starts_with("Work on this checklist item"), "{args}");
}

#[test]
fn a_push_marks_when_its_tab_landed_once() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    server.ok(&["new-tab"]);
    let tabs = server.list()["sessions"][0]["tabs"].clone();
    let mine = tabs[1]["id"].as_str().unwrap().to_string();
    let other = tabs[0]["id"].as_str().unwrap().to_string();
    let landed_at = |tab: &str| server.ok(&["show", "-t", tab, "@autopilot_landed_at"]);
    server.ok(&["set", "-t", &mine, "@autopilot", "1700000000"]);
    assert_eq!(landed_at(&mine), "", "not before its push");

    server.ok(&["set", "-t", &mine, "@autopilot_pushed", "abc1234"]);
    let first = landed_at(&mine);
    assert!(
        first.trim().parse::<i64>().unwrap() > 1_700_000_000,
        "{first}"
    );
    std::thread::sleep(Duration::from_millis(1100));
    server.ok(&["set", "-t", &mine, "@autopilot_autoland", "abc1234"]);
    assert_eq!(landed_at(&mine), first, "set once");

    // A tab the mode didn't open gets none.
    server.ok(&["set", "-t", &other, "@autopilot_pushed", "abc1234"]);
    assert_eq!(landed_at(&other), "");
}

/// A repository is worked once its tickets and its way to land are set,
/// its tabs landing through queue-and-clean's PR to the default branch.
#[test]
fn a_repository_is_worked_once_its_tickets_and_way_are_set() {
    let notes = TempDir::new("sbn");
    std::fs::write(
        notes.path().join("Work.md"),
        "# Work\n\n- [ ] First thing\n",
    )
    .unwrap();
    let server = TestServer::start_with_env(&[("NOTES_DIR", notes.path().to_str().unwrap())]);
    common::write_settings(
        &server.home,
        json!({"notifications": false, "tips": false, "github": false, "linear": false, "pause_when_away": false}),
    );
    Claude::new().install(&server.home.join("bin"));
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    git(&repo, &["branch", "team/next"]);
    let repo = repo.canonicalize().unwrap();
    let mut client = server.attach(120, 40);
    client.wait_text("$");
    let fields = |target: &str| {
        json!({
            "note": "Work.md", "repo": repo.to_str().unwrap(), "target": target,
            "slots": 1, "cap": 1, "limit": "$5",
            "ready_only": false, "land_without_asking": true, "hands_free": false,
            "skipped": [], "skipped_of": "", "taken_back": [],
        })
        .to_string()
    };
    // The repository's tickets decide where its work comes from, with no
    // default: unset or Linear's, it doesn't start.
    let repos = server.home.join(".config/switchboard/repos.json");
    std::fs::create_dir_all(repos.parent().unwrap()).unwrap();
    let key = repo.join(".git").to_str().unwrap().to_string();
    for (entry, says) in [
        (
            json!({}),
            "ticket source isn't set: choose it in Settings' Tickets row",
        ),
        (
            json!({ "tickets": "linear" }),
            "keeps its work in Linear, which autopilot can't take",
        ),
        (json!({ "tickets": "github" }), "its issue label isn't set"),
    ] {
        std::fs::write(&repos, json!({ &key: entry }).to_string()).unwrap();
        let (code, _, err) = server.run(&["autopilot-start", &fields("")]);
        assert_ne!(code, 0, "{entry}");
        assert!(err.contains(says), "{entry}: {err}");
    }
    assert!(!server.state.join("autopilot.json").exists());
    std::fs::write(&repos, json!({ &key: { "tickets": "notes" } }).to_string()).unwrap();
    let (code, _, err) = server.run(&["autopilot-start", &fields("")]);
    assert_ne!(code, 0, "no way to land set");
    assert!(err.contains("lands nothing yet"), "{err}");
    // Still set to the direct landing, which is gone: it takes no work.
    std::fs::write(
        &repos,
        json!({ &key: { "tickets": "notes", "lands": "direct" } }).to_string(),
    )
    .unwrap();
    let (code, _, err) = server.run(&["autopilot-start", &fields("")]);
    assert_ne!(code, 0, "a direct landing set");
    assert!(err.contains("is still set to the direct landing"), "{err}");
    std::fs::write(
        &repos,
        json!({ &key: { "tickets": "notes", "lands": "auto-merge" } }).to_string(),
    )
    .unwrap();
    let said = server.ok(&["autopilot-start", &fields("")]);
    assert_eq!(
        said.trim(),
        "Working Work: 1 at a time, up to 1 tabs, in ~/repo"
    );
    // Given its ID as it started, the note is settled again by hand.
    std::fs::File::options()
        .write(true)
        .open(notes.path().join("Work.md"))
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(120))
        .unwrap();
    wait("its tab opened", &server, || !opened(&server).is_empty());
}

/// An autopilot tab whose PR merged (`@autopilot_merged`, which
/// queue-and-clean sets as its watch sees the merge) counts as landed once
/// back in the main clone, freeing its slot, and its issue is kept out of
/// the queue, its claim label taken off with no comment and no close:
/// GitHub closes it by the PR's `Closes #<n>` and the comment is
/// `switchboard item-done`'s, as for a tab of yours.
#[cfg(feature = "net")]
#[test]
fn a_merged_pr_s_tab_lands_and_takes_its_issue_s_claim_label_off() {
    use common::http::{Fake, Reply};
    use switchboard::autopilot::issues;
    let id = "a1b2c3";
    let mut github = Fake::github("test-token", move |request| {
        match (request.method.as_str(), request.path()) {
            ("POST", "/graphql") => Some(Reply::json(
                200,
                json!({ "data": {
                    "viewer": { "login": "me" },
                    "repository": { "issue": {
                        "labels": { "nodes": [{ "name": "autopilot" }, { "name": issues::WORKING }] },
                        "comments": { "nodes": [{
                            "body": issues::claim_comment(id, "issue/12-x"),
                            "createdAt": "2026-11-18T19:00:00Z",
                            "author": { "login": "me" }
                        }] }
                    } }
                } }),
            )),
            ("DELETE", "/repos/acme/widgets/issues/12/labels/autopilot%3A%20working") => {
                Some(Reply::json(200, json!([])))
            }
            _ => None,
        }
    });
    github.expect_refusals();
    let (graphql, api) = (github.graphql_url(), github.url.clone());
    let (_notes, _note, server, mut client, repo) = set_up_in(
        json!({ "github": true }),
        "# Work\n\n- [ ] First thing\n- [ ] Second thing\n",
        &[],
        &[
            ("GH_TOKEN", "test-token"),
            ("SWITCHBOARD_GITHUB_GRAPHQL", &graphql),
            ("SWITCHBOARD_GITHUB_API", &api),
        ],
    );
    std::fs::write(
        server.home.join(".config/switchboard/autopilot-claim.json"),
        json!({ "id": id }).to_string(),
    )
    .unwrap();
    client.wait_text("WAITING ON YOU");
    let first = |server: &TestServer| {
        opened(server)
            .into_iter()
            .find(|t| t["options"]["@autopilot_item"] == "First thing")
    };
    wait("the first item's tab in its worktree", &server, || {
        first(&server).is_some_and(|t| t["options"]["@autopilot_in"] == "1")
    });
    let tab = first(&server).unwrap();
    let tab_id = tab["id"].as_str().unwrap().to_string();
    let pane = tab["panes"][0]["id"].as_str().unwrap().to_string();
    server.ok(&["set", "-t", &tab_id, "@autopilot_issue", "acme/widgets#12"]);

    // Its PR merged, then queue-and-clean hands the tab back to the main clone.
    server.ok(&["set", "-t", &tab_id, "@autopilot_merged", "abc1234"]);
    assert!(
        !server
            .ok(&["show", "-t", &tab_id, "@autopilot_landed_at"])
            .trim()
            .is_empty(),
        "its merge marks when it landed"
    );
    server.ok(&[
        "respawn-pane",
        "-k",
        "-t",
        &pane,
        "-c",
        repo.to_str().unwrap(),
    ]);
    wait("the tab marked landed", &server, || {
        first(&server).is_some_and(|t| t["options"]["@autopilot_left"].is_string())
    });
    let label = "/repos/acme/widgets/issues/12/labels/autopilot%3A%20working";
    wait("the claim's label taken off", &server, || {
        github
            .seen()
            .iter()
            .any(|r| r.method == "DELETE" && r.path() == label)
    });
    let mode = mode(&server);
    assert_eq!(mode["landed"][0]["hash"], "abc1234", "{mode}");
    assert!(
        mode["skipped"]
            .as_array()
            .is_some_and(|s| s.iter().any(|x| x["text"] == "First thing")),
        "the landed issue is kept out of the queue: {mode}"
    );
    let wrote: Vec<String> = github
        .seen()
        .iter()
        .filter(|r| r.path().starts_with("/repos/acme/widgets/issues/12") && r.method != "DELETE")
        .map(|r| format!("{} {}", r.method, r.path()))
        .collect();
    assert!(wrote.is_empty(), "{wrote:?}");
}

/// A script starts it through `autopilot-start`, with the fields it sends checked and saved as the
/// settings box saves them; run by hand it is refused, since it turns on
/// Hands-free and Land without asking with no question, and so is a second
/// start while it is on.
#[test]
fn its_commands_start_change_show_and_pause_it_and_a_start_by_hand_is_refused() {
    let notes = TempDir::new("sbn");
    std::fs::write(
        notes.path().join("Work.md"),
        "# Work\n\n- [ ] First thing\n",
    )
    .unwrap();
    let server = TestServer::start_with_env(&[("NOTES_DIR", notes.path().to_str().unwrap())]);
    common::write_settings(
        &server.home,
        json!({"notifications": false, "tips": false, "github": false, "linear": false}),
    );
    Claude::new().install(&server.home.join("bin"));
    let repo = server.home.join("repo");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    let repo = repo.canonicalize().unwrap();
    let config = server.home.join(".config/switchboard");
    std::fs::write(
        config.join("repos.json"),
        json!({ repo.join(".git").to_str().unwrap(): { "lands": "auto-merge", "tickets": "notes" } })
            .to_string(),
    )
    .unwrap();
    let fields = json!({
        "note": "Work.md", "repo": repo.to_str().unwrap(), "target": "",
        "slots": 2, "cap": 3, "limit": "$5",
        "ready_only": false, "land_without_asking": false, "hands_free": true,
        "skipped": [], "skipped_of": "", "taken_back": [],
    })
    .to_string();
    let (code, _, err) = server.typed_in("%0", &["autopilot-start", &fields]);
    assert_ne!(code, 0);
    assert!(err.contains("never run by hand"), "{err}");
    assert!(!server.state.join("autopilot.json").exists());
    let said = server.ok(&["autopilot-start", &fields]);
    assert_eq!(
        said.trim(),
        "Working Work: 2 at a time, up to 3 tabs, in ~/repo"
    );
    let m = mode(&server);
    assert_eq!(m["on"], true);
    assert_eq!(m["handsFree"], true);
    assert_eq!(m["landWithoutAsking"], true);
    let (code, _, err) = server.run(&["autopilot-start", &fields]);
    assert_ne!(code, 0);
    assert!(err.contains("already working"), "{err}");

    // The Home tab's Settings form, saved while it works, changes it.
    let mut fewer: Value = serde_json::from_str(&fields).unwrap();
    fewer["slots"] = json!(1);
    let said = server.ok(&["autopilot-start", "--change", &fewer.to_string()]);
    assert!(said.starts_with("Autopilot: "), "{said}");
    assert_eq!(mode(&server)["slots"], 1);
    assert_eq!(mode(&server)["on"], true);

    // Its board, for the Home tab: on, its note, its columns.
    let board = || -> Value { serde_json::from_str(&server.ok(&["autopilot-board"])).unwrap() };
    let b = board();
    assert_eq!(b["on"], true);
    assert_eq!(b["note"], "Work");
    assert_eq!(b["paused"], false);
    assert_eq!(b["slots"], 1);
    assert_eq!(b["landedToday"], 0);
    let columns: Vec<&str> = b["columns"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c[0].as_str().unwrap())
        .collect();
    assert_eq!(
        columns,
        [
            "Next up",
            "Blocked",
            "Working",
            "Waiting on you",
            "Landing",
            "Landed",
            "Skipped"
        ]
    );

    // Paused and resumed from it, saying since when it is paused.
    assert_eq!(server.ok(&["autopilot-pause", "on"]).trim(), "Paused");
    assert_eq!(mode(&server)["paused"], true);
    let b = board();
    assert_eq!(b["paused"], true);
    assert!(b["pausedAt"].as_i64().unwrap() > 0, "{b}");
    assert_eq!(server.ok(&["autopilot-pause", "off"]).trim(), "Resumed");
    assert_eq!(board()["paused"], false);
    assert_eq!(board()["pausedAt"], Value::Null);
}

/// An issue in line that no tab is on, asked for whole by the macOS app,
/// says once its read has ended, here as GitHub can't be reached.
#[test]
fn an_issue_in_line_read_whole_says_once_its_read_has_ended() {
    use common::frontend::TestFrontend;
    use switchboard_protocol::frontend::{Frontend, Wanted};
    use switchboard_protocol::server::{Change, Reply};
    use switchboard_protocol::state::{Holds, Part};
    let nowhere = "http://127.0.0.1:9";
    let (_notes, _note, server, _client, _repo) = set_up_in(
        json!({ "github": true }),
        "# Work\n\n- [ ] One\n- [ ] Two\n- [ ] Three\n- [ ] acme/notes#163: Time it\n",
        &[],
        &[
            ("SWITCHBOARD_GITHUB_API", nowhere),
            ("SWITCHBOARD_GITHUB_GRAPHQL", nowhere),
        ],
    );
    let parts = [Part::Views, Part::Tickets];
    let mut frontend = TestFrontend::connect(&server, Frontend::Mac, &parts);
    let id = switchboard_protocol::TicketId("acme/notes#163".into());
    let has_it = |view: &switchboard_protocol::state::View| {
        let mut items = view.groups.iter().flat_map(|g| &g.items);
        items.any(|i| i.ticket.as_ref() == Some(&id) && i.work.is_some())
    };
    let is_there = frontend.state("the views", |p| match p {
        Holds::Views { views } => Some(views.iter().any(has_it)),
        _ => None,
    });
    if !is_there {
        frontend.changed("the issue in line", |c| {
            matches!(c, Change::View { view } if has_it(view)).then_some(())
        });
    }
    let asked = Wanted::Ticket { ticket: id.clone() };
    match frontend.ask(asked) {
        Reply::Ticket { ticket } => assert_eq!(ticket.text, None),
        other => panic!("{other:?}"),
    }
    frontend.changed("its read ended", |c| {
        matches!(c, Change::Ticket { ticket } if ticket.id == id && !ticket.read.reading)
            .then_some(())
    });
}

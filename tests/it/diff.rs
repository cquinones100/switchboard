//! M-d as someone uses it, against a server of the test's own: in a branch
//! of a throwaway repository (its origin a bare one beside it, so the base
//! is fetched without the network), M-d puts `switchboard diff` in the
//! pane's place, its story told by a stand-in claude that streams a canned
//! answer (test/diff-story.test.js's stand-in), opening on its Story view,
//! the outline listing its chapters; q ends the diff and the pane is back, its shell as it was.
//! And `switchboard diff --ahead` tells the same story with nothing drawn,
//! keeping it where M-d finds it, once per commit. lazygit (a stand-in)
//! takes a pane's place the same way, from M-p's command and from mission
//! control's menu on a tab, as the diff does from that menu. M-p's
//! working tree command shows the changes not yet committed, those not
//! staged (a file git doesn't know yet among them) and those staged. `c`
//! in the diff goes through the branch's commits one at a time. M-p's
//! "Clear this tab's diff cache" removes the story, order and PR base kept
//! for the tab's branch after a yes, keeping a story being told. M-d
//! runs to the working tree: what isn't
//! committed is marked ● and listed last in the Diff view, placed in the
//! story's chapters (Also changed where none explains it), edits made while the diff is open come in on R, and a branch with
//! nothing to show gets a box saying so in place of the diff. On the default
//! branch M-d shows its commits not yet pushed, and its heading names the
//! base and what it is to the branch. M-p with the diff in front lists the
//! diff's own commands first, and a pick runs in the diff.

use crate::common;

use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

use common::stand_in::{self, Claude, sh_quote};
use common::{BIN, TestServer};
use serde_json::{Value, json};

/// Settings for the tests: no desktop notifications or tips, GitHub off
/// (so the base is origin's default branch, and nothing is told ahead).
fn settings(server: &TestServer) {
    let all = json!({"notifications": false, "tips": false, "github": false, "linear": false});
    common::write_settings(&server.home, all);
}

/// Runs git in `dir` with an identity of its own.
fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {out:?}");
}

/// A repository whose `feature` branch changes two files since `main`, with
/// a bare origin: gives the clone.
fn repository(root: &Path) -> std::path::PathBuf {
    let seed = root.join("seed");
    std::fs::create_dir_all(seed.join("src")).unwrap();
    git(&seed, &["init", "-q"]);
    git(&seed, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    std::fs::write(seed.join("src/a.js"), "export const a = 1;\n").unwrap();
    std::fs::write(seed.join("src/b.js"), "export const b = 1;\n").unwrap();
    git(&seed, &["add", "."]);
    git(&seed, &["commit", "-q", "-m", "start"]);
    let origin = root.join("origin.git");
    git(
        root,
        &[
            "clone",
            "-q",
            "--bare",
            &seed.to_string_lossy(),
            &origin.to_string_lossy(),
        ],
    );
    let work = root.join("work");
    git(
        root,
        &[
            "clone",
            "-q",
            &origin.to_string_lossy(),
            &work.to_string_lossy(),
        ],
    );
    // Its commits are yours, as the look for habits checks.
    git(&work, &["config", "user.email", "t@example.com"]);
    git(&work, &["checkout", "-q", "-b", "feature"]);
    std::fs::write(work.join("src/a.js"), "export const a = 2;\n").unwrap();
    std::fs::write(work.join("src/b.js"), "export const b = 2;\n").unwrap();
    git(&work, &["commit", "-q", "-am", "Change both"]);
    work
}

/// A stand-in claude, as strict as Claude Code about how it is called:
/// reads what it is given, notes that it was asked, and streams an answer
/// a chapter at a time, then the whole of it, after the line naming its
/// session.
fn stand_in_claude(home: &Path) {
    stand_in_claude_after(home, "");
}

/// As `stand_in_claude`, answering only once `release` is there, so the
/// diff's story cover stays up until the test lets it go.
fn held_claude(home: &Path, release: &Path) {
    let wait = format!(
        "while [ ! -e {} ]; do sleep 0.1; done\n",
        sh_quote(&release.to_string_lossy())
    );
    stand_in_claude_after(home, &wait);
}

/// The stand-in, running `wait` (shell) after it notes the ask.
fn stand_in_claude_after(home: &Path, wait: &str) {
    let pieces = [
        r#"{"title": "Change both", "chapters": [{"id": "c1", "title": "Change the core", "claim": "a changes.", "watch": "Old callers of a.", "hunks": [{"id": "src/a.js#1", "note": "Check a."}]}"#,
        r#", {"id": "c2", "title": "Follow it", "claim": "b follows.", "hunks": ["src/b.js#1"]}]}"#,
    ];
    // A session's first line names it and its model, as Claude Code's
    // stream does.
    let init = json!({"type": "system", "subtype": "init", "session_id": "copy-1", "model": "claude-opus-5-5"});
    let mut lines: Vec<String> = std::iter::once(init.to_string())
        .chain(pieces
        .iter()
        .map(|text| {
            json!({"type": "stream_event", "event": {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": text}}})
                .to_string()
        }))
        .collect();
    lines.push(json!({"type": "result", "result": pieces.concat()}).to_string());
    let asked = home.join("claude-asked");
    // The look for the story's habits (the diff's habits.rs), told by its
    // --safe-mode, answers at once with one JSON result: a duplicate
    // naming a place src/b.js still holds.
    let habits = json!({"findings": [{"chapter": 1, "kind": "duplicate", "says": "a repeats b.", "places": [{"path": "src/b.js", "line": 1, "code": "export const b"}]}]});
    let look = json!({"type": "result", "is_error": false, "result": habits.to_string()});
    let mut answer = format!(
        "cat > /dev/null\necho \"asked $*\" >> {asked}\ncase \" $* \" in *\" --safe-mode \"*) printf '%s\\n' {look}; exit 0;; esac\n{wait}",
        asked = sh_quote(&asked.to_string_lossy()),
        look = sh_quote(&look.to_string()),
    );
    for line in lines {
        answer.push_str(&format!("sleep 0.2\nprintf '%s\\n' {}\n", sh_quote(&line)));
    }
    Claude::new().answer(&answer).install(&home.join("bin"));
}

/// How many stories the stand-in was asked for, told by the story's own
/// prompt: the server asks its claude other things meanwhile (a connector's
/// lookup, which streams too, a few seconds after it starts), and Haiku's
/// order of the files, so counting every ask, or every streamed one, counts
/// whatever a slow run lets in.
fn stories_asked(home: &Path) -> usize {
    std::fs::read_to_string(home.join("claude-asked"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("You make the case for a code change to the team"))
        .count()
}

/// How many looks for a story's habits the stand-in was asked for.
fn looks_asked(home: &Path) -> usize {
    std::fs::read_to_string(home.join("claude-asked"))
        .unwrap_or_default()
        .lines()
        .filter(|l| l.contains("You review a code change for the habits"))
        .count()
}

fn panes(server: &TestServer) -> Vec<Value> {
    server.list()["sessions"][0]["tabs"][0]["panes"]
        .as_array()
        .cloned()
        .unwrap_or_default()
}

fn wait_until(what: &str, mut ok: impl FnMut() -> bool) {
    let deadline = common::deadline(std::time::Duration::from_secs(15));
    while !ok() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn m_d_puts_the_diff_in_the_panes_place_and_q_puts_the_pane_back() {
    let server = TestServer::start();
    settings(&server);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());

    let mut client = server.attach(140, 36);
    client.wait_text("$");
    let first = panes(&server)[0]["id"].as_str().unwrap().to_string();
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });

    client.send(b"\x1bd");
    let screen = client.wait_text(" 1 Change the core");
    let row = screen
        .iter()
        .position(|l| l.contains(" 1 Change the core"))
        .unwrap();
    let later = screen
        .iter()
        .position(|l| l.contains(" 2 Follow it"))
        .unwrap();
    assert!(row < later, "the chapters in order: {screen:?}");
    client.type_text("]");
    client.wait_text("Check a.");
    client.wait_text("Old callers of a.");
    // Too narrow for its changes side by side, the column draws the old
    // line over the new.
    let seen = client.wait_text("+ export const a = 2;");
    let new = seen
        .iter()
        .position(|l| l.contains("+ export const a = 2;"))
        .unwrap();
    assert!(
        seen[new - 1].contains("- export const a = 1;"),
        "the old line over the new: {seen:?}"
    );
    let shown = panes(&server);
    assert_eq!(
        shown.len(),
        1,
        "in the pane's place, not beside it: {shown:?}"
    );
    assert_ne!(shown[0]["id"], first.as_str());
    assert_eq!(shown[0]["options"]["@in_place"], "diff");
    assert_eq!(shown[0]["options"]["@parked_pane"], first.as_str());
    assert_eq!(
        stories_asked(&server.home),
        1,
        "the story was asked of claude"
    );
    // Kept for the next time, under the diff's key.
    let kept = server.home.join(".cache/switchboard/diff-story");
    wait_until("the story kept", || {
        std::fs::read_dir(&kept)
            .map(|d| {
                d.flatten()
                    .any(|e| e.path().extension().is_some_and(|x| x == "txt"))
            })
            .unwrap_or(false)
    });

    client.type_text("q");
    wait_until("the pane back", || {
        let now = panes(&server);
        now.len() == 1 && now[0]["id"] == first.as_str()
    });
    let back = panes(&server);
    assert!(back[0]["options"].get("@pane_parked").is_none(), "{back:?}");
    client.type_text("echo pane-is-back\r");
    client.wait_text("pane-is-back");

    // M-d again opens the story kept, with no new ask for it.
    let before = stories_asked(&server.home);
    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");
    assert_eq!(
        stories_asked(&server.home),
        before,
        "the story came from the cache; asked:\n{}",
        std::fs::read_to_string(server.home.join("claude-asked")).unwrap_or_default()
    );
    // M-d pressed in the diff closes it too.
    client.send(b"\x1bd");
    wait_until("the pane back again", || {
        panes(&server)[0]["id"] == first.as_str()
    });
}

/// Whether a row of the screen holding `name` (the list's row for it) is
/// marked ● as not committed yet.
#[test]
fn the_pointer_over_the_diff_s_pane_is_the_shape_the_diff_names() {
    let server = TestServer::start();
    settings(&server);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());
    let mut client = server.attach_as("xterm-ghostty", 140, 36);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });
    let count = |client: &mut common::TestClient, name: &str| {
        client.screen();
        let needle = format!("\x1b]22;{name}\x1b\\").into_bytes();
        client
            .raw
            .windows(needle.len())
            .filter(|w| *w == needle)
            .count()
    };
    // Over the shell's pane, the beam.
    client.send(b"\x1b[<35;100;20M");
    client.wait_sent("the beam over the shell", b"\x1b]22;text\x1b\\");

    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");
    client.type_text("m/diff\r");
    client.wait_text("CHANGES");
    let screen = client.wait_text("export const a = 2;");
    // Where `text` is on the screen, as a mouse report names a cell in it.
    // The list's chosen row, under its accent bar, for a file's name.
    let place = |text: &str| {
        let row = screen
            .iter()
            .position(|l| l.contains(text) && (!text.ends_with(".js") || l.contains("│▌")))
            .unwrap();
        let col = screen[row].find(text).unwrap();
        (screen[row][..col].chars().count() + 2, row + 1)
    };
    // A file's row in the diff's list is pressed by a click: a hand.
    let hands = count(&mut client, "pointer");
    let (col, row) = place("a.js");
    client.send(format!("\x1b[<35;{col};{row}M").as_bytes());
    wait_until("a hand over the file's row", || {
        count(&mut client, "pointer") == hands + 1
    });
    assert_eq!(panes(&server)[0]["options"]["@pointer"], "pointer");
    // The diff's text takes the beam again, said by the diff.
    let beams = count(&mut client, "text");
    let (col, row) = place("export const a = 2;");
    client.send(format!("\x1b[<35;{col};{row}M").as_bytes());
    wait_until("the beam over the diff's text", || {
        count(&mut client, "text") == beams + 1
    });
    assert_eq!(panes(&server)[0]["options"]["@pointer"], "text");
    assert_eq!(count(&mut client, "pointer"), hands + 1);
    // M-d closes the diff under a mouse that stays where it is: the shell
    // back in its place has the beam at once, whatever the diff last said.
    let (col, row) = place("a.js");
    client.send(format!("\x1b[<35;{col};{row}M").as_bytes());
    wait_until("the hand again", || {
        count(&mut client, "pointer") == hands + 2
    });
    // Copy mode entered by its keys takes the clicks, so the beam is back
    // under the same mouse, and the hand once copy mode is left.
    let beams = count(&mut client, "text");
    client.send(b"\x1bb[");
    wait_until("the beam in copy mode", || {
        count(&mut client, "text") == beams + 1
    });
    client.send(b"q");
    wait_until("the hand after copy mode", || {
        count(&mut client, "pointer") == hands + 3
    });
    let beams = count(&mut client, "text");
    client.send(b"\x1bd");
    wait_until("the pane back", || {
        panes(&server)[0]["options"]["@in_place"].is_null()
    });
    wait_until("the beam over the shell again", || {
        count(&mut client, "text") == beams + 1
    });
    assert!(panes(&server)[0]["options"]["@pointer"].is_null());
}

fn marked(screen: &[String], name: &str) -> bool {
    screen
        .iter()
        .filter(|l| l.contains(name))
        .any(|l| l.contains('●'))
}

#[test]
fn m_d_lists_whats_not_committed_marked_last_and_r_reads_it_again() {
    let server = TestServer::start();
    settings(&server);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());
    let mut client = server.attach(140, 36);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });

    // A clean branch: its commits' story, nothing marked in the Diff.
    client.send(b"\x1bd");
    client.wait_text(" 2 Follow it");
    client.type_text("m/diff\r");
    let screen = client.wait_text("src/b.js");
    assert!(
        !marked(&screen, "a.js") && !marked(&screen, "b.js"),
        "{screen:?}"
    );
    // Edits made while the diff is open come in on R: b.js changed again
    // and a file git doesn't know yet, listed last, each marked, and in
    // the story the new file under Also changed.
    std::fs::write(work.join("src/b.js"), "export const b = 3;\n").unwrap();
    std::fs::write(work.join("src/c.js"), "export const c = 1;\n").unwrap();
    client.type_text("R");
    let screen = client.wait_text("NOT COMMITTED YET");
    let at = |text: &str| screen.iter().position(|l| l.contains(text)).unwrap();
    assert!(at("  src/a.js") < at("NOT COMMITTED YET"), "{screen:?}");
    assert!(at("NOT COMMITTED YET") < at("● src/c.js"), "{screen:?}");
    assert!(
        at("● src/b.js") < at("NOT COMMITTED YET"),
        "a file in both keeps its committed page: {screen:?}"
    );
    assert!(
        marked(&screen, "b.js") && marked(&screen, "c.js"),
        "{screen:?}"
    );
    assert!(!marked(&screen, "a.js"), "{screen:?}");
    // The commits' story kept: editing tells no new one.
    assert_eq!(stories_asked(&server.home), 1);
    // The new file, the file on disk on its side, its bar saying so.
    client.type_text("G");
    let screen = client.wait_text("export const c = 1;");
    assert!(
        screen
            .iter()
            .any(|l| l.contains("c.js") && l.contains("working tree")),
        "{screen:?}"
    );
    // The Story view at the chosen file's entry: the new file's Also
    // changed.
    client.type_text("m/story\r");
    client.wait_text("▌3 Also changed");
    client.type_text("q");
    wait_until("the pane back", || {
        panes(&server)[0]["options"].get("@in_place").is_none()
    });
}

#[test]
fn m_d_says_when_there_is_nothing_to_show_and_shows_uncommitted_changes_alone() {
    let server = TestServer::start();
    settings(&server);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());
    // No commits past the base, and nothing changed.
    git(&work, &["reset", "-q", "--hard", "origin/main"]);
    let mut client = server.attach(140, 36);
    client.wait_text("$");
    let first = panes(&server)[0]["id"].as_str().unwrap().to_string();
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });
    let back = |server: &TestServer| {
        wait_until("the pane back", || {
            let now = panes(server);
            now.len() == 1 && now[0]["id"] == first.as_str()
        });
    };

    client.send(b"\x1bd");
    client.wait_text("Nothing to show: no commits past origin/main and no uncommitted changes");
    back(&server);
    client.type_text("\x1b");
    client.wait_for("the box closed", |s| {
        !s.iter().any(|l| l.contains("Nothing to show"))
    });

    // A file git doesn't know yet: the uncommitted page alone, with no
    // story asked for.
    std::fs::write(work.join("notes.txt"), "a thought\n").unwrap();
    client.send(b"\x1bd");
    let screen = client.wait_text("NOT COMMITTED YET");
    assert!(marked(&screen, "notes.txt"), "{screen:?}");
    client.wait_text("a thought");
    // Neither a story nor Haiku's order: the only asks are the server's
    // own, a connector's lookup, which names its tool.
    let asked = std::fs::read_to_string(server.home.join("claude-asked")).unwrap_or_default();
    assert!(
        asked.lines().all(|l| l.contains("mcp__")),
        "Haiku isn't asked: {asked}"
    );
    client.type_text("q");
    back(&server);
}

#[test]
fn m_d_shows_the_default_branchs_unpushed_commits_and_names_the_base_with_no_pr() {
    let server = TestServer::start();
    let all = json!({"notifications": false, "tips": false, "github": false, "linear": false});
    common::write_settings(&server.home, all);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());
    // On main, two commits origin doesn't have yet.
    git(&work, &["checkout", "-q", "main"]);
    git(&work, &["merge", "-q", "--ff-only", "feature"]);
    std::fs::write(work.join("src/b.js"), "export const b = 3;\n").unwrap();
    git(&work, &["commit", "-q", "-am", "Change b again"]);
    let mut client = server.attach(170, 36);
    client.wait_text("$");
    let first = panes(&server)[0]["id"].as_str().unwrap().to_string();
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });
    let back = |server: &TestServer| {
        wait_until("the pane back", || {
            let now = panes(server);
            now.len() == 1 && now[0]["id"] == first.as_str()
        });
    };

    client.send(b"\x1bd");
    client.wait_text("against origin/main · 2 unpushed");
    // Each commit's file is in a chapter of its own.
    client.type_text("j");
    client.wait_text("src/a.js");
    client.type_text("j");
    client.wait_text("src/b.js");
    client.type_text("q");
    back(&server);

    // Pushed, with nothing uncommitted: nothing origin's main lacks.
    git(&work, &["push", "-q", "origin", "main"]);
    client.send(b"\x1bd");
    client.wait_text("Nothing here that origin's main lacks: no unpushed commits and no");
    back(&server);
    client.type_text("\x1b");
    client.wait_for("the box closed", |s| {
        !s.iter().any(|l| l.contains("Nothing here"))
    });

    // A branch cut from another branch on origin compares with that one,
    // whose own commit isn't shown as this branch's.
    git(&work, &["checkout", "-q", "-b", "under"]);
    std::fs::write(work.join("src/under.js"), "export const u = 1;\n").unwrap();
    git(&work, &["add", "."]);
    git(&work, &["commit", "-q", "-m", "Add under"]);
    git(&work, &["push", "-q", "origin", "under"]);
    git(
        &work,
        &["checkout", "-q", "-b", "over", "--track", "origin/under"],
    );
    std::fs::write(work.join("src/a.js"), "export const a = 4;\n").unwrap();
    std::fs::write(work.join("src/b.js"), "export const b = 4;\n").unwrap();
    git(&work, &["commit", "-q", "-am", "Change both over under"]);
    client.send(b"\x1bd");
    client.wait_text("against origin/under (no PR)");
    client.type_text("m/diff\r");
    let screen = client.wait_text("CHANGES");
    assert!(!screen.iter().any(|l| l.contains("under.js")), "{screen:?}");
    client.type_text("q");
    back(&server);

    // Another branch checked out at the same commit asks for its base
    // again rather than take the one kept for the branch before it: with
    // no upstream, the default branch, so under's commit is its own too.
    // The Diff view, used last, first; the Story view names the base.
    git(&work, &["checkout", "-q", "-b", "same", "--no-track"]);
    client.send(b"\x1bd");
    client.wait_text("CHANGES");
    client.wait_text("under.js");
    // The Story view opens at the chosen file's chapter: gg goes up to
    // the case.
    client.type_text("m/story\r");
    client.wait_text("▌1 Change the core");
    client.type_text("gg");
    client.wait_text("against origin/main (no PR)");
    client.type_text("q");
    back(&server);

    // A branch with no PR and no upstream of its own names the default
    // branch.
    git(
        &work,
        &["checkout", "-q", "-b", "alone", "--no-track", "origin/main"],
    );
    std::fs::write(work.join("src/a.js"), "export const a = 5;\n").unwrap();
    std::fs::write(work.join("src/b.js"), "export const b = 5;\n").unwrap();
    git(&work, &["commit", "-q", "-am", "Change both alone"]);
    client.send(b"\x1bd");
    client.wait_text("against origin/main (no PR)");
    client.type_text("q");
    back(&server);
}

#[test]
fn the_story_is_told_ahead_once_per_commit_where_m_d_finds_it() {
    let dir = common::TempDir::new("sbd");
    let home = dir.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    stand_in_claude(&home);
    let work = repository(dir.path());
    let path = std::env::var("PATH").unwrap_or_default();
    let ahead = || {
        Command::new(BIN)
            .args(["diff", "--ahead"])
            .arg(&work)
            .env("HOME", &home)
            .env("PATH", format!("{}:{path}", home.join("bin").display()))
            .env("SWITCHBOARD_STATE_DIR", dir.path().join("s"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("SWITCHBOARD")
            .env_remove("SWITCHBOARD_PANE")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    std::fs::create_dir_all(home.join(".config/switchboard")).unwrap();
    std::fs::write(
        home.join(".config/switchboard/settings.json"),
        json!({"github": false}).to_string(),
    )
    .unwrap();
    let out = ahead();
    assert!(
        out.status.success(),
        "told: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    let kept = home.join(".cache/switchboard/diff-story");
    let mut stories: Vec<String> = std::fs::read_dir(&kept)
        .unwrap()
        .flatten()
        .map(|e| e.path().extension().unwrap().to_string_lossy().into_owned())
        .collect();
    stories.sort();
    assert_eq!(
        stories,
        ["habits", "model", "txt"],
        "one story kept with its model and its habits, no progress left behind"
    );
    assert_eq!((stories_asked(&home), looks_asked(&home)), (1, 1));
    assert!(ahead().status.success());
    assert_eq!(
        (stories_asked(&home), looks_asked(&home)),
        (1, 1),
        "once per commit"
    );
}

#[test]
fn no_look_for_habits_runs_in_an_untrusted_worktree_or_with_the_story_off() {
    let dir = common::TempDir::new("sbh");
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join(".config/switchboard")).unwrap();
    let settings = home.join(".config/switchboard/settings.json");
    std::fs::write(&settings, json!({"github": false}).to_string()).unwrap();
    stand_in_claude(&home);
    let work = repository(dir.path());
    let path = std::env::var("PATH").unwrap_or_default();
    let run = |args: &[&str]| {
        Command::new(BIN)
            .args(args)
            .current_dir(&work)
            .env("HOME", &home)
            .env("PATH", format!("{}:{path}", home.join("bin").display()))
            .env("SWITCHBOARD_STATE_DIR", dir.path().join("s"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("SWITCHBOARD")
            .env_remove("SWITCHBOARD_PANE")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    // The story off: nothing told ahead, nothing looked for.
    std::fs::write(
        &settings,
        json!({"github": false, "diff_story": false}).to_string(),
    )
    .unwrap();
    assert!(run(&["diff", "--ahead"]).status.success());
    assert_eq!((stories_asked(&home), looks_asked(&home)), (0, 0));
    // Someone else's code: the story told, its habits never looked for,
    // and diff-story says why.
    std::fs::write(&settings, json!({"github": false}).to_string()).unwrap();
    git(&work, &["config", "switchboard.untrusted", "true"]);
    let told = run(&["diff", "--ahead"]);
    assert!(told.status.success(), "{told:?}");
    assert_eq!((stories_asked(&home), looks_asked(&home)), (1, 0));
    let story = String::from_utf8_lossy(&run(&["diff-story"]).stdout).into_owned();
    assert!(
        story.contains("**Habits:** Not looked for: the worktree holds someone else's code."),
        "{story}"
    );
    // A branch with commits by someone else: the same, saying so.
    git(&work, &["config", "--unset", "switchboard.untrusted"]);
    git(&work, &["config", "user.email", "me@example.com"]);
    let story = String::from_utf8_lossy(&run(&["diff-story"]).stdout).into_owned();
    assert!(
        story.contains("**Habits:** Not looked for: the branch has commits by someone else"),
        "{story}"
    );
    assert_eq!(looks_asked(&home), 0);
}

#[test]
fn diff_story_prints_the_story_kept_for_the_branch_and_says_when_there_is_none() {
    let dir = common::TempDir::new("sbs");
    let home = dir.path().join("home");
    std::fs::create_dir_all(home.join(".config/switchboard")).unwrap();
    std::fs::write(
        home.join(".config/switchboard/settings.json"),
        json!({"github": false}).to_string(),
    )
    .unwrap();
    stand_in_claude(&home);
    let work = repository(dir.path());
    let path = std::env::var("PATH").unwrap_or_default();
    let run = |args: &[&str]| {
        Command::new(BIN)
            .args(args)
            .current_dir(&work)
            .env("HOME", &home)
            .env("PATH", format!("{}:{path}", home.join("bin").display()))
            .env("SWITCHBOARD_STATE_DIR", dir.path().join("s"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("SWITCHBOARD")
            .env_remove("SWITCHBOARD_PANE")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let text = |out: &std::process::Output| String::from_utf8_lossy(&out.stdout).into_owned();

    // Nothing told yet: said so, nothing asked of Claude.
    let none = run(&["diff-story"]);
    assert!(none.status.success(), "{none:?}");
    assert!(
        text(&none).starts_with("No story told for this change yet"),
        "{}",
        text(&none)
    );
    assert!(!home.join("claude-asked").exists());

    let told = run(&["diff", "--ahead"]);
    assert!(told.status.success(), "{told:?}");
    let story = run(&["diff-story"]);
    assert!(story.status.success(), "{story:?}");
    let story = text(&story);
    assert!(story.starts_with("# Change both\n"), "{story}");
    assert!(story.contains("## 1. Change the core"), "{story}");
    assert!(story.contains("`src/a.js:1` Check a."), "{story}");
    assert!(
        story.contains("**a changes.**\n\n> ⚠ Watch: Old callers of a."),
        "{story}"
    );
    assert!(story.contains("## 2. Follow it"), "{story}");
    // Under the title, when the story was told and at which commit, then
    // when this read was and at which.
    let head = String::from_utf8(
        Command::new("git")
            .args([
                "-C",
                &work.to_string_lossy(),
                "rev-parse",
                "--short=7",
                "HEAD",
            ])
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap()
    .trim()
    .to_string();
    let provenance = story.lines().nth(2).unwrap_or("");
    assert!(
        provenance.starts_with("Told by ")
            && provenance.contains(&format!(" on {head}. Read at "))
            && provenance.ends_with(&format!(" on {head}.")),
        "{story}"
    );
    // Its read line aside, which says when each was read.
    let without_read = |story: &str| -> String {
        story
            .lines()
            .filter(|l| !l.contains("Read at "))
            .collect::<Vec<_>>()
            .join("\n")
    };
    // The habits looked for ahead, in the same run, each place checked.
    assert!(
        story.contains("**Habits:** 1 habit: 1 duplicate"),
        "{story}"
    );
    assert!(
        story.contains("- **Repeats:** a repeats b.\n  - `src/b.js:1` `export const b`"),
        "{story}"
    );

    // A file changed since the last commit stays out: the story is
    // placed against the committed change it was told of.
    std::fs::write(work.join("src/c.js"), "export const c = 1;\n").unwrap();
    let with_new = text(&run(&["diff-story"]));
    assert_eq!(without_read(&with_new), without_read(&story), "{with_new}");

    // The page says both in its case line, as it draws no footer.
    let page = text(&run(&["diff-story", "--html"]));
    assert!(
        page.contains(&format!(" on {head}. Read at ")) && page.contains("Told by "),
        "{page}"
    );

    let file = run(&["diff-story", "--path"]);
    assert!(file.status.success(), "{file:?}");
    let file = text(&file);
    let file = Path::new(file.trim());
    assert!(
        file.starts_with(home.join(".cache/switchboard/diff-story")) && file.is_file(),
        "{file:?}"
    );
    assert_eq!((stories_asked(&home), looks_asked(&home)), (1, 1));
}

#[test]
fn lazygit_and_the_diff_take_the_panes_place_from_the_palette_and_a_tabs_menu() {
    let server = TestServer::start();
    settings(&server);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());
    let mut client = server.attach(140, 36);
    client.wait_text("$");
    let first = panes(&server)[0]["id"].as_str().unwrap().to_string();
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });

    // With no lazygit installed, the command says so.
    let installed = Command::new("sh")
        .args(["-c", "command -v lazygit"])
        .stdout(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    if !installed {
        server.ok(&["press", "lazygit"]);
        client.wait_text("lazygit isn't installed");
        client.type_text("x");
    }

    // A stand-in lazygit, which waits until C-c, lazygit's own quit.
    stand_in::lazygit(&server.home.join("bin"));
    server.ok(&["press", "lazygit"]);
    client.wait_text("stand-in lazygit in");
    let shown = panes(&server);
    assert_eq!(shown.len(), 1, "in the pane's place: {shown:?}");
    assert_eq!(shown[0]["options"]["@in_place"], "lazygit");
    assert_eq!(shown[0]["options"]["@parked_pane"], first.as_str());
    // Switchboard's settings are written beside its own state, for
    // LG_CONFIG_FILE to name, never where lazygit reads its own config.
    let settings = server.home.join(".local/share/switchboard/lazygit.yml");
    assert!(
        std::fs::read_to_string(&settings)
            .unwrap()
            .contains("quitOnTopLevelReturn: true")
    );
    server.ok(&["press", "lazygit"]);
    wait_until("the pane back after C-c", || {
        panes(&server)[0]["id"] == first.as_str()
    });

    // Mission control's menu on the tab: lazygit, then the diff, each
    // reached with j, since a menu's options have no letters of their own.
    let take = |client: &mut common::TestClient, label: &str| {
        for _ in 0..20 {
            let screen = client.wait_text(label);
            if screen.iter().any(|l| l.contains('›') && l.contains(label)) {
                client.type_text("\r");
                return;
            }
            let before = screen.join("\n");
            client.type_text("j");
            client.wait_for("the cursor to move", |s| s.join("\n") != before);
        }
        panic!("{label} not reached");
    };
    client.type_text("\x1b ");
    client.wait_text("MISSION CONTROL");
    client.type_text("\r");
    client.wait_text("Go to tab 1");
    take(&mut client, "lazygit");
    client.wait_text("stand-in lazygit in");
    assert_eq!(panes(&server)[0]["options"]["@in_place"], "lazygit");
    server.ok(&["press", "lazygit"]);
    wait_until("the pane back again", || {
        panes(&server)[0]["id"] == first.as_str()
    });
    client.type_text("\x1b ");
    client.wait_text("MISSION CONTROL");
    client.type_text("\r");
    take(&mut client, "Its diff (M-d)");
    wait_until("the diff in the pane's place", || {
        panes(&server)[0]["options"]["@in_place"] == "diff"
    });
    client.wait_text(" 1 Change the core");
    client.type_text("]");
    client.wait_text("export const a = 2;");
}

#[test]
fn the_working_trees_changes_show_staged_and_not_in_their_own_lists() {
    let server = TestServer::start();
    let all = json!({"notifications": false, "tips": false, "github": false, "linear": false});
    common::write_settings(&server.home, all);
    let work = repository(server.dir.path());
    std::fs::write(work.join("src/a.js"), "export const a = 3;\n").unwrap();
    git(&work, &["add", "src/a.js"]);
    std::fs::write(work.join("src/a.js"), "export const a = 4;\n").unwrap();
    std::fs::write(work.join("new.txt"), "brand new\n").unwrap();

    let mut client = server.attach(140, 36);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });
    server.ok(&["press", "diff-working-tree"]);
    let screen = client.wait_text("STAGED CHANGES");
    let at = |text: &str| screen.iter().position(|l| l.contains(text)).unwrap();
    assert!(at("CHANGES") < at("STAGED CHANGES"), "{screen:?}");
    client.wait_text("brand new");
    client.type_text("j");
    let screen = client.wait_text("export const a = 4;");
    let row = screen.iter().find(|l| l.contains("a = 4;")).unwrap();
    assert!(
        row.contains("export const a = 3;"),
        "the index beside the file: {row:?}"
    );
    client.type_text("j");
    // The staged file's preview, HEAD beside the index, already sits under
    // the file before it, so wait for the first row holding the index's line
    // to be the one beside HEAD's, not for HEAD's line alone.
    client.wait_for("HEAD beside the index", |s| {
        s.iter()
            .find(|l| l.contains("a = 3;"))
            .is_some_and(|l| l.contains("export const a = 2;"))
    });
    assert_eq!(panes(&server)[0]["options"]["@in_place"], "diff");
    client.send(b"\x1bd");
    wait_until("the pane back", || {
        panes(&server)[0]["options"].get("@in_place").is_none()
    });
}

#[test]
fn m_p_with_the_diff_in_front_lists_its_commands_first_and_a_pick_runs_in_it() {
    let server = TestServer::start();
    settings(&server);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());
    let mut client = server.attach(140, 36);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });
    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");
    // To the Diff view, from which the palette's pick goes back.
    client.type_text("}");
    client.wait_text("CHANGES");

    client.send(b"\x1bp");
    let screen = client.wait_text("Diff: The Story view");
    let row = |words: &str| screen.iter().position(|l| l.contains(words));
    let story = row("Diff: The Story view").unwrap();
    assert!(
        screen[story].contains(" { } "),
        "the table's key: {:?}",
        screen[story]
    );
    assert_eq!(
        row("Diff: The Diff view"),
        Some(story + 1),
        "the menu's order: {screen:#?}"
    );
    let workspace = screen
        .iter()
        .position(|l| l.contains("Split pane to the right"));
    assert!(
        workspace.is_none_or(|w| story < w),
        "the diff's rows lead: {screen:#?}"
    );
    client.type_text("story view");
    client.wait_for("the pick chosen", |s| {
        s.iter()
            .any(|l| l.contains('›') && l.contains("Diff: The Story view"))
    });
    client.type_text("\r");
    client.wait_for("the Story view", |s| {
        s.iter().any(|l| l.contains("The case")) && !s.iter().any(|l| l.contains("CHANGES"))
    });
}

#[test]
fn c_in_the_diff_goes_through_the_branchs_commits_one_at_a_time() {
    let server = TestServer::start();
    let all = json!({"notifications": false, "tips": false, "github": false, "linear": false});
    common::write_settings(&server.home, all);
    let work = repository(server.dir.path());
    std::fs::write(work.join("src/b.js"), "export const b = 3;\n").unwrap();
    git(&work, &["commit", "-q", "-am", "Bump b again"]);

    let mut client = server.attach(140, 36);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });
    client.send(b"\x1bd");
    client.wait_text("CHANGES");
    client.type_text("c");
    client.wait_text("Commit 1 of 2");
    client.wait_text("Change both");
    let screen = client.wait_text("export const a = 2;");
    let row = screen.iter().find(|l| l.contains("a = 2;")).unwrap();
    assert!(
        row.contains("export const a = 1;"),
        "the first commit's own change: {row:?}"
    );
    client.type_text("m/next commit\r");
    client.wait_text("Commit 2 of 2");
    client.wait_text("Bump b again");
    let screen = client.wait_text("export const b = 3;");
    let row = screen.iter().find(|l| l.contains("b = 3;")).unwrap();
    assert!(
        row.contains("export const b = 2;"),
        "the second commit's own change: {row:?}"
    );
    client.type_text("c");
    client.wait_text("CHANGES");
    client.type_text("q");
    wait_until("the pane back", || {
        panes(&server)[0]["options"].get("@in_place").is_none()
    });
}

#[test]
fn clearing_the_tabs_diff_cache_removes_its_story_order_and_base_after_a_yes() {
    let server = TestServer::start();
    settings(&server);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());
    // The story told ahead, as M-d finds it, and the base kept with it.
    let path = std::env::var("PATH").unwrap_or_default();
    let out = Command::new(BIN)
        .args(["diff", "--ahead"])
        .arg(&work)
        .env("HOME", &server.home)
        .env(
            "PATH",
            format!("{}:{path}", server.home.join("bin").display()),
        )
        .env("SWITCHBOARD_STATE_DIR", server.dir.path().join("ahead"))
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("SWITCHBOARD")
        .env_remove("SWITCHBOARD_PANE")
        .env_remove("SWITCHBOARD_SETTINGS")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let cache = server.home.join(".cache/switchboard");
    let story_dir = cache.join("diff-story");
    let story = std::fs::read_dir(&story_dir)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "txt"))
        .expect("a story kept");
    std::fs::write(story_dir.join("unrelated.txt"), "another diff's story\n").unwrap();
    let based = || std::fs::read_dir(cache.join("diff-base")).map_or(0, |d| d.count());
    assert_eq!(based(), 1, "the PR base kept for the worktree");
    // Haiku's order of its files, where M-d keeps it.
    let change = switchboard::diff::git::read_change(&work, "origin/main").unwrap();
    let order = switchboard::diff::order::order_file(
        &change.top,
        &change.left,
        &change.right,
        &switchboard::diff::order::ordered(&change),
    );
    let order = cache.join("diff-order").join(order.file_name().unwrap());
    std::fs::create_dir_all(order.parent().unwrap()).unwrap();
    std::fs::write(&order, r#"["src/a.js", "src/b.js"]"#).unwrap();
    // And of the diff M-d opens, from the same merge base to the working tree.
    let whole = switchboard::diff::git::read_to_work_tree(&work, "origin/main").unwrap();
    let (left, right) = whole.order_sides();
    let working_order = switchboard::diff::order::order_file(
        &whole.top,
        left,
        right,
        &switchboard::diff::order::ordered(&whole),
    );
    let working_order = cache
        .join("diff-order")
        .join(working_order.file_name().unwrap());
    assert_ne!(working_order, order);
    std::fs::write(&working_order, r#"["src/b.js", "src/a.js"]"#).unwrap();

    let mut client = server.attach(140, 36);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", work.display()));
    let tab = server.list()["sessions"][0]["tabs"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    wait_until("the tab named from the work", || {
        server
            .ok(&["show", "-t", &tab, "@tab_path"])
            .trim()
            .ends_with("work")
    });
    let clear = |client: &mut common::TestClient, said: &str| {
        server.ok(&["press", "clear-diff-cache"]);
        client.wait_text("Clear this tab's diff cache?");
        client.type_text("\r");
        client.wait_text(said);
        client.type_text("\x1b");
        client.wait_for("the box closed", |s| {
            !s.iter().any(|l| l.contains("diff cache is cleared"))
        });
    };
    // While another program tells it, the story is kept.
    let partial = story.with_extension("partial");
    std::fs::write(&partial, "{}").unwrap();
    clear(
        &mut client,
        "This tab's diff cache is cleared: 3 files. Its story is being told",
    );
    assert!(story.exists(), "the story being told kept");
    assert!(!order.exists(), "the order gone");
    assert!(!working_order.exists(), "the working tree's order gone too");
    assert_eq!(based(), 0, "the PR base gone");
    // Then the base is asked for again, and cleared with the story.
    std::fs::remove_file(&partial).unwrap();
    clear(&mut client, "This tab's diff cache is cleared: 3 files.");
    assert!(!story.exists(), "the story gone");
    assert!(story_dir.join("unrelated.txt").exists(), "another's kept");
    assert_eq!(based(), 0);
    // Nothing told again.
    let kept: Vec<String> = std::fs::read_dir(&story_dir)
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(kept, ["unrelated.txt"]);
}

#[test]
fn m_g_closes_the_note_beside_a_diff_in_the_panes_place() {
    // Room beside the pane for pictures, not for a view.
    let server = TestServer::start_with_settings(r#"{"lone_pane_width": "150"}"#);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());
    let notes = server.home.join("Notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(notes.join("Plan.md"), "# Plan\n").unwrap();
    let mut client = server.attach_as("xterm-ghostty", 240, 40);
    client.wait_text("$");
    server.ok(&["set", "@tab_note", "Plan.md"]);
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        let cwd = panes(&server)[0]["cwd"].clone();
        cwd.as_str().is_some_and(|d| d.ends_with("work"))
    });
    let shot = server.dir.path().join("shot.png");
    common::four_colours(&shot, 64);
    server.ok(&["look", shot.to_str().unwrap()]);
    client.wait_text("shot.png");
    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");
    assert_eq!(panes(&server).len(), 1, "in the pane's place");
    client.send(b"\x1be");
    wait_until("the note beside it", || panes(&server).len() == 2);
    client.send(b"\x1bg");
    client.wait_text("h Esc M-g");
    let left = panes(&server);
    assert_eq!(left.len(), 1, "the note alone closed: {left:?}");
    assert_eq!(left[0]["options"]["@in_place"], "diff");
}

#[test]
fn m_d_opens_beside_a_narrow_lone_pane_and_in_its_place_without_the_room() {
    let server = TestServer::start();
    let quiet = json!({"notifications": false, "tips": false, "github": false, "linear": false});
    let with = |more: Value| {
        let mut all = quiet.clone();
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        common::write_settings(&server.home, all);
    };
    with(json!({"lone_pane_width": "80"}));
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());

    let mut client = server.attach(240, 36);
    client.wait_text("$");
    let first = panes(&server)[0]["id"].as_str().unwrap().to_string();
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd and the pane capped", || {
        let now = panes(&server);
        now[0]["cwd"].as_str().is_some_and(|d| d.ends_with("work")) && now[0]["cols"] == 80
    });
    let side = server.list()["sessions"][0]["sidebar"]["columns"]
        .as_u64()
        .unwrap();

    // Room to spare: the diff beside the pane, taking three quarters of
    // the spread, the pane narrowed to the rest.
    let spread = 240 - side;
    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");
    let shown = panes(&server);
    assert_eq!(shown.len(), 2, "beside the pane: {shown:?}");
    assert_eq!(shown[0]["id"], first.as_str());
    let share = spread * 3 / 4;
    assert_eq!(shown[1]["cols"].as_u64().unwrap(), share);
    assert_eq!(shown[0]["cols"].as_u64().unwrap(), spread - share - 1);
    assert_eq!(shown[1]["options"]["@in_place"], "diff");
    assert!(shown[0]["options"].get("@pane_parked").is_none());
    // M-d in the diff closes it: one capped pane again, focused.
    client.send(b"\x1bd");
    wait_until("one capped pane again", || {
        let now = panes(&server);
        now.len() == 1 && now[0]["id"] == first.as_str() && now[0]["cols"] == 80
    });
    client.type_text("echo pane-is-back\r");
    client.wait_text("pane-is-back");

    // With the share at the spare columns, the pane keeps its width (81,
    // to know the settings were read).
    with(json!({"lone_pane_width": "81", "diff_beside_share": "spare"}));
    wait_until("the pane at 81", || panes(&server)[0]["cols"] == 81);
    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");
    let shown = panes(&server);
    assert_eq!(shown.len(), 2, "beside the pane: {shown:?}");
    assert_eq!(shown[0]["cols"], 81);
    assert_eq!(shown[1]["cols"].as_u64().unwrap(), spread - 82);
    client.send(b"\x1bd");
    wait_until("one capped pane again", || panes(&server).len() == 1);
    with(json!({"lone_pane_width": "80"}));

    // One column too few to spare (79): in the pane's place.
    let wider = 240 - side - 1 - 79;
    with(json!({"lone_pane_width": wider.to_string()}));
    wait_until("the pane wider", || panes(&server)[0]["cols"] == wider);
    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");
    let shown = panes(&server);
    assert_eq!(shown.len(), 1, "in the pane's place: {shown:?}");
    assert_eq!(shown[0]["options"]["@parked_pane"], first.as_str());
    client.send(b"\x1bd");
    wait_until("the pane back", || {
        panes(&server)[0]["id"] == first.as_str()
    });

    // Something beside the pane already: in its place.
    with(json!({"lone_pane_width": "80"}));
    wait_until("capped again", || panes(&server)[0]["cols"] == 80);
    client.send(format!("{}L", "\x1b").as_bytes());
    wait_until("a split", || panes(&server).len() == 2);
    server.ok(&["select-pane", "-t", &first]);
    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");
    let shown = panes(&server);
    assert_eq!(shown.len(), 2, "in the pane's place: {shown:?}");
    assert!(shown.iter().all(|p| p["id"] != first.as_str()));
}

#[test]
fn the_pane_resize_keys_move_the_lists_edge_and_go_back_to_the_pane_from_the_diff() {
    let server = TestServer::start();
    settings(&server);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());

    let mut client = server.attach(140, 36);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });
    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");

    // The list has the keys as the diff opens: C-M-S-l reaches the diff,
    // which widens its list and keeps the width.
    let kept = server.state.join("diff-list-width");
    let width = || {
        std::fs::read_to_string(&kept)
            .ok()
            .and_then(|t| t.trim().parse::<u16>().ok())
    };
    assert_eq!(width(), None, "no width kept before a key");
    let tab = server.list()["sessions"][0]["tabs"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    client.send(b"\x1b[108;8u");
    wait_until("the list's width kept", || width().is_some());
    let first = width().unwrap();
    client.send(b"\x1b[104;8u");
    wait_until("the list 5 columns narrower", || width() == Some(first - 5));
    assert_eq!(
        server.ok(&["show", "-t", &tab, "@lone_width"]).trim(),
        "",
        "the pane's own edge left alone"
    );

    // With the keys in the diff's side, the diff hands the key back and
    // the pane's own edge moves, as it does with no diff open.
    client.send(b"\t");
    client.send(b"\x1b[104;8u");
    wait_until("the pane's own edge moved", || {
        !server
            .ok(&["show", "-t", &tab, "@lone_width"])
            .trim()
            .is_empty()
    });
    assert_eq!(width(), Some(first - 5), "the list's width as it was");
}

/// Tab 1 with the diff open in it under its story's cover, the story held
/// until `release` is written: the server, its client and `release`.
fn diff_under_its_cover(extra: Value) -> (TestServer, common::TestClient, std::path::PathBuf) {
    let server = TestServer::start();
    let mut all = json!({"notifications": false, "tips": false, "github": false, "linear": false});
    all.as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    common::write_settings(&server.home, all);
    let release = server.home.join("release");
    held_claude(&server.home, &release);
    let work = repository(server.dir.path());
    let mut client = server.attach(140, 36);
    client.wait_text("$");
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });
    client.send(b"\x1bd");
    client.wait_text("telling the change as a story");
    (server, client, release)
}

fn tab_ids(server: &TestServer) -> Vec<String> {
    server.list()["sessions"][0]["tabs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["id"].as_str().unwrap().to_string())
        .collect()
}

/// A tab's `@tab_ready`, "" when it has none.
fn ready_of(server: &TestServer, tab: &str) -> String {
    server
        .run(&["show", "-t", tab, "@tab_ready"])
        .1
        .trim()
        .to_string()
}

#[test]
fn the_workspaces_keys_and_c_w_reach_past_the_diffs_story_cover_and_esc_and_t_reach_the_cover() {
    let (server, mut client, _release) = diff_under_its_cover(json!({}));
    server.ok(&["new-tab", "-d"]);
    // M-2, as a terminal speaking the kitty keyboard protocol sends it, and
    // M-1 back.
    client.send(b"\x1b[50;3u");
    client.wait_for("tab 2 in front", |s| {
        !s.iter().any(|l| l.contains("telling the change"))
    });
    client.send(b"\x1b1");
    client.wait_text("telling the change as a story");
    // M-Space, mission control.
    client.type_text("\x1b ");
    client.wait_text("MISSION CONTROL");
    client.type_text("\x1b");
    client.wait_text("telling the change as a story");
    // M-j, the open tabs to pick from.
    client.send(b"\x1b[106;3u");
    client.wait_for("the Map view's filter", |s| {
        s[0].contains(" Map ") && s[0].contains("/▏")
    });
    client.type_text("\x1b");
    client.wait_text("telling the change as a story");
    // C-w l, the diff's own pair, reaches the pane beside the diff.
    let active = || {
        panes(&server)
            .into_iter()
            .find(|p| p["active"] == true)
            .and_then(|p| p["id"].as_str().map(str::to_string))
    };
    let diff = active().expect("the diff's pane in front");
    let beside = server.ok(&["split", "-d"]).trim().to_string();
    client.send(b"\x17l");
    wait_until("the pane beside in front", || {
        active().as_deref() == Some(beside.as_str())
    });
    // Closed again, so the diff has its width back for what follows.
    server.ok(&["kill-pane", "-t", &beside]);
    wait_until("the diff in front again", || {
        active().as_deref() == Some(diff.as_str())
    });
    client.wait_text("telling the change as a story");
    // The cover's own keys still reach it: t shows the answer so far, and
    // Esc the diff.
    client.type_text("t");
    client.wait_text("t shows the chapters");
    client.type_text("\x1b");
    client.wait_text("export const a = 2;");
}

#[test]
fn a_diff_that_finishes_loading_while_you_are_elsewhere_puts_its_tab_under_needs_you() {
    let (server, mut client, release) = diff_under_its_cover(json!({}));
    let first = tab_ids(&server)[0].clone();
    server.ok(&["new-tab"]);
    client.wait_for("tab 2 in front", |s| {
        !s.iter().any(|l| l.contains("telling the change"))
    });
    std::fs::write(&release, "").unwrap();
    wait_until("tab 1 marked ready", || ready_of(&server, &first) == "Diff");
    // Its row under Needs you says so, and a notification names it.
    client.wait_for("its row saying Diff ready", |s| {
        s.iter()
            .any(|l| l.contains("Diff ready") && !l.contains("in tab"))
    });
    client.wait_text("NEEDS YOU");
    client.wait_text("Diff ready in tab 1");
    // Dismissing the notification, from mission control's Notifications,
    // takes the tab's mark with it.
    client.type_text("\x1b ");
    client.wait_text("MISSION CONTROL");
    client.type_text("vnotifications\r");
    client.wait_for("the notification chosen", |s| {
        s.iter()
            .any(|l| l.contains('›') && l.contains("Diff ready in tab 1"))
            || s.iter().any(|l| l.contains("Diff ready in tab 1"))
    });
    client.type_text("\r");
    client.wait_text("Dismiss it");
    for _ in 0..10 {
        let screen = client.screen();
        if screen
            .iter()
            .any(|l| l.contains('›') && l.contains("Dismiss it"))
        {
            break;
        }
        let before = screen.join("\n");
        client.type_text("j");
        client.wait_for("the cursor to move", |s| s.join("\n") != before);
    }
    client.type_text("\r");
    wait_until("the mark gone with it", || {
        ready_of(&server, &first).is_empty()
    });
    client.type_text("\x1b");
    client.wait_for("mission control closed", |s| {
        !s.iter().any(|l| l.contains("MISSION CONTROL"))
    });
    client.wait_for("the sidebar without it", |s| {
        !s.iter().any(|l| l.contains("Diff ready"))
    });
    // Marked again, going back clears it, mark and notification.
    server.ok(&["ready", "-t", &first, "Diff"]);
    client.wait_text("Diff ready in tab 1");
    client.send(b"\x1b1");
    client.wait_text(" 1 Change the core");
    wait_until("the mark cleared", || ready_of(&server, &first).is_empty());
    client.wait_for("the sidebar without it", |s| {
        !s.iter().any(|l| l.contains("Diff ready"))
    });
}

#[test]
fn a_diff_that_finishes_loading_in_front_or_with_the_setting_off_marks_nothing() {
    // In front throughout.
    let (server, mut client, release) = diff_under_its_cover(json!({}));
    let first = tab_ids(&server)[0].clone();
    std::fs::write(&release, "").unwrap();
    client.wait_text(" 1 Change the core");
    std::thread::sleep(Duration::from_millis(500) * common::patience());
    assert_eq!(ready_of(&server, &first), "");
}

#[test]
fn lazygit_opens_beside_a_narrow_lone_pane_at_the_diffs_share() {
    let server = TestServer::start();
    let quiet = json!({"notifications": false, "tips": false, "github": false, "linear": false});
    let with = |more: Value| {
        let mut all = quiet.clone();
        all.as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        common::write_settings(&server.home, all);
    };
    with(json!({"lone_pane_width": "80"}));
    stand_in_claude(&server.home);
    stand_in::lazygit(&server.home.join("bin"));
    let work = repository(server.dir.path());

    let mut client = server.attach(240, 36);
    client.wait_text("$");
    let first = panes(&server)[0]["id"].as_str().unwrap().to_string();
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd and the pane capped", || {
        let now = panes(&server);
        now[0]["cwd"].as_str().is_some_and(|d| d.ends_with("work")) && now[0]["cols"] == 80
    });
    let side = server.list()["sessions"][0]["sidebar"]["columns"]
        .as_u64()
        .unwrap();
    let spread = 240 - side;

    // Beside the pane, at the diff's share of the spread.
    server.ok(&["press", "lazygit"]);
    client.wait_text("stand-in lazygit in");
    let shown = panes(&server);
    assert_eq!(shown.len(), 2, "beside the pane: {shown:?}");
    assert_eq!(shown[0]["id"], first.as_str());
    let share = spread * 3 / 4;
    assert_eq!(shown[1]["cols"].as_u64().unwrap(), share);
    assert_eq!(shown[0]["cols"].as_u64().unwrap(), spread - share - 1);
    assert_eq!(shown[1]["options"]["@in_place"], "lazygit");
    assert!(shown[0]["options"].get("@pane_parked").is_none());
    // The same key quits it: one capped pane again.
    server.ok(&["press", "lazygit"]);
    wait_until("one capped pane again", || {
        let now = panes(&server);
        now.len() == 1 && now[0]["id"] == first.as_str() && now[0]["cols"] == 80
    });

    // One column too few to spare (79): in the pane's place.
    let wider = spread - 1 - 79;
    with(json!({"lone_pane_width": wider.to_string()}));
    wait_until("the pane wider", || panes(&server)[0]["cols"] == wider);
    server.ok(&["press", "lazygit"]);
    client.wait_text("stand-in lazygit in");
    let shown = panes(&server);
    assert_eq!(shown.len(), 1, "in the pane's place: {shown:?}");
    assert_eq!(shown[0]["options"]["@parked_pane"], first.as_str());
    server.ok(&["press", "lazygit"]);
    wait_until("the pane back", || {
        panes(&server)[0]["id"] == first.as_str()
    });
}

#[test]
fn m_d_and_m_e_take_the_side_panel_from_each_other_beside_a_narrow_lone_pane() {
    let server = TestServer::start();
    common::write_settings(
        &server.home,
        json!({"notifications": false, "tips": false, "github": false, "linear": false,
            "lone_pane_width": "80"}),
    );
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());

    let mut client = server.attach(240, 36);
    client.wait_text("$");
    let first = panes(&server)[0]["id"].as_str().unwrap().to_string();
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd and the pane capped", || {
        let now = panes(&server);
        now[0]["cwd"].as_str().is_some_and(|d| d.ends_with("work")) && now[0]["cols"] == 80
    });

    // M-e: Notes beside the pane, in your home, with nothing asked.
    server.ok(&["set", "@tab_note_asked", "1"]);
    client.send(b"\x1be");
    wait_until("Notes beside", || {
        let now = panes(&server);
        now.len() == 2 && now[1]["options"]["@notes_pane"] == "1"
    });
    let notes = panes(&server)[1]["id"].as_str().unwrap().to_string();

    // M-d pressed in Notes: the diff in Notes' place beside the pane, on
    // the pane's directory, the pane keeping its place.
    server.ok(&["select-pane", "-t", &notes]);
    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");
    wait_until("the diff in Notes' place", || {
        let now = panes(&server);
        now.len() == 2
            && now[0]["id"] == first.as_str()
            && now[1]["options"]["@in_place"] == "diff"
            && !now.iter().any(|p| p["id"] == notes.as_str())
    });
    assert!(panes(&server)[0]["options"].get("@pane_parked").is_none());

    // M-e with the diff beside: Notes in its place, the pane given its cap
    // back.
    client.send(b"\x1be");
    wait_until("Notes in the diff's place, the pane at its cap", || {
        let now = panes(&server);
        now.len() == 2
            && now[0]["id"] == first.as_str()
            && now[0]["cols"] == 80
            && now[1]["options"]["@notes_pane"] == "1"
    });
}

/// `switchboard diff-story --behavior-dir` in `work`, under `home`.
fn behavior_dir(home: &Path, work: &Path) -> std::process::Output {
    Command::new(BIN)
        .args(["diff-story", "--behavior-dir"])
        .current_dir(work)
        .env("HOME", home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("SWITCHBOARD")
        .env_remove("SWITCHBOARD_PANE")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// The folder it printed, with what its `change.json` says.
fn runs_folder(home: &Path, work: &Path) -> (std::path::PathBuf, Value) {
    let out = behavior_dir(home, work);
    assert!(out.status.success(), "{out:?}");
    let folder = std::path::PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    let change = std::fs::read_to_string(folder.join("change.json")).unwrap();
    (folder, serde_json::from_str(&change).unwrap())
}

/// Runs of one command, as /behavior-diff writes them: refused on the base.
fn write_runs(folder: &Path, change: &Value) {
    std::fs::write(folder.join("1-before.txt"), "error: no list\n").unwrap();
    std::fs::write(folder.join("1-after.txt"), "arrivals 3\n").unwrap();
    common::four_colours(&folder.join("1-old.png"), 64);
    common::four_colours(&folder.join("1-new.png"), 64);
    let runs = json!({
        "commit": change["commit"],
        "base": change["base"],
        "uncommitted": change["uncommitted"],
        "runs": [{
            "command": "bin/desk arrivals",
            "why": "Lists the guests.",
            "before": {"status": 1, "text": "1-before.txt"},
            "after": {"status": 0, "text": "1-after.txt"},
            "images": [{"name": "Desk", "before": "1-old.png", "after": "1-new.png"}],
        }],
    });
    std::fs::write(folder.join("runs.json"), runs.to_string()).unwrap();
}

/// Chooses `option` in the diff's menu.
fn choose_in_menu(client: &mut common::TestClient, option: &str) {
    client.type_text("m");
    client.wait_text("Tell it again");
    client.type_text(&format!("/{option}"));
    client.wait_for("the option alone", |s| {
        s.iter().any(|l| l.contains(option)) && !s.iter().any(|l| l.contains("Tell it again"))
    });
    client.type_text("\r");
}

#[test]
fn show_what_it_does_is_sent_to_the_tabs_claude_past_a_draft_and_its_runs_become_a_chapter() {
    let server = TestServer::start();
    settings(&server);
    stand_in_claude(&server.home);
    let work = repository(server.dir.path());
    let mut client = server.attach_as("xterm-ghostty", 140, 40);
    client.wait_text("$");
    let pane = panes(&server)[0]["id"].as_str().unwrap().to_string();
    client.type_text(&format!("cd {}\r", work.display()));
    wait_until("the shell to cd", || {
        panes(&server)[0]["cwd"]
            .as_str()
            .is_some_and(|d| d.ends_with("work"))
    });
    // The stand-in for the tab's Claude: a prompt box, what is typed in it
    // echoed there, each line sent printed under it.
    let script = server.dir.path().join("claude.sh");
    let rule = "─".repeat(60);
    std::fs::write(
        &script,
        format!(
            "printf '\\033[?2004h'\nsent=\nwhile :; do\nprintf '\\033[H\\033[2J%s\\n\\n%s\\n%s\\033[2;1H❯ ' '{rule}' '{rule}' \"$sent\"\nread -r l || exit\nsent=\"$sent got $l\"\ndone\n"
        ),
    )
    .unwrap();
    client.type_text(&format!(". {}\r", script.display()));
    client.wait_text("❯");
    let pid = panes(&server)[0]["pid"].as_u64().unwrap();
    let sessions = server.home.join(".claude/sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(
        sessions.join(format!("{pid}.json")),
        json!({"pid": pid, "entrypoint": "cli", "sessionId": "s"}).to_string(),
    )
    .unwrap();
    wait_until("the pane read as Claude's", || {
        panes(&server)[0]["runs_claude"] == true
    });
    client.type_text("half a thought");
    client.wait_text("❯ half a thought");

    client.send(b"\x1bd");
    client.wait_text(" 1 Change the core");
    client.wait_text("Nothing has run yet");
    wait_until("the story kept", || stories_asked(&server.home) == 1);
    client.wait_text("1 duplicate");
    choose_in_menu(&mut client, "Show what it does when it runs");
    // Claude back in its place with the focus, the command sent once and
    // the draft typed back, unsent.
    client.wait_text("got /behavior-diff /");
    client.wait_for("the draft typed back", |s| {
        s.iter()
            .any(|l| l.contains("❯") && l.contains("half a thought"))
    });
    let shown = server.ok(&["capture-pane", "-t", &pane]);
    assert_eq!(shown.matches("got ").count(), 1, "{shown}");
    assert_eq!(panes(&server)[0]["id"], pane.as_str());

    // What it ran becomes the chapter, while the diff is open, on a branch
    // made since it opened too.
    client.send(b"\x1bd");
    client.wait_text("Nothing has run yet");
    git(&work, &["switch", "-q", "-c", "renamed"]);
    let (folder, change) = runs_folder(&server.home, &work);
    write_runs(&folder, &change);
    client.wait_text("1 run");
    client.type_text("]");
    client.wait_text("before exit 1");
    client.wait_text("+ arrivals 3");
    // Its images over the diff, which is where the pane was.
    choose_in_menu(&mut client, "Show the images before and after");
    client.wait_text("tab-1 Before and after");
    client.wait_sent("the images' data, inline", b"t=d");
    client.send(b"\x1b\x1b");
    client.wait_text("before exit 1");
    // A commit later they are out of date.
    git(&work, &["commit", "-q", "--allow-empty", "-m", "more"]);
    client.wait_text("Out of date: run on ");
}

#[test]
fn the_runs_go_in_diff_story_unless_made_with_uncommitted_edits_and_never_run_untrusted_code() {
    let dir = common::TempDir::new("sbr");
    let home = dir.path().join("home");
    common::write_settings(&home, json!({"github": false}));
    stand_in_claude(&home);
    let work = repository(dir.path());
    let path = std::env::var("PATH").unwrap_or_default();
    let run = |args: &[&str]| -> String {
        let out = Command::new(BIN)
            .args(args)
            .current_dir(&work)
            .env("HOME", &home)
            .env("PATH", format!("{}:{path}", home.join("bin").display()))
            .env("SWITCHBOARD_STATE_DIR", dir.path().join("s"))
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env_remove("SWITCHBOARD")
            .env_remove("SWITCHBOARD_PANE")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    // No base kept yet, as after a commit M-d hasn't read: it is found.
    let (_, first) = runs_folder(&home, &work);

    run(&["diff", "--ahead"]);
    let (folder, change) = runs_folder(&home, &work);
    assert_eq!(change["uncommitted"], false);
    assert_eq!(change["base"], first["base"]);
    assert_ne!(
        change["prefix"], first["prefix"],
        "files of its own each time"
    );
    let base = change["baseWorktree"].as_str().unwrap();
    assert!(base.contains("/.cache/switchboard/behavior-diff/work-") && base.ends_with("/base"));
    write_runs(&folder, &change);
    let story = run(&["diff-story"]);
    let at = |words: &str| {
        story
            .find(words)
            .unwrap_or_else(|| panic!("{words}: {story}"))
    };
    assert!(at("## When it runs") < at("## 1. Change the core"));
    assert!(at("error: no list") < at("arrivals 3"), "{story}");
    assert!(run(&["diff-story", "--html"]).contains("When it runs"));

    // Runs of edits not committed stay on the computer.
    std::fs::write(work.join("src/a.js"), "export const a = 3;\n").unwrap();
    let (folder, change) = runs_folder(&home, &work);
    assert_eq!(change["uncommitted"], true);
    write_runs(&folder, &change);
    assert!(!run(&["diff-story"]).contains("When it runs"));
    assert!(!run(&["diff-story", "--html"]).contains("arrivals 3"));

    // A file it can't read is said, so the skill can mend it.
    std::fs::write(folder.join("runs.json"), "{").unwrap();
    let broken = behavior_dir(&home, &work);
    assert!(String::from_utf8_lossy(&broken.stderr).contains("runs.json can't be read"));

    // Nor someone else's commits, checked out by hand.
    git(
        &work,
        &[
            "-c",
            "user.email=fork@example.com",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            "theirs",
        ],
    );
    let theirs = behavior_dir(&home, &work);
    assert_eq!(theirs.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&theirs.stderr).contains("trusted-dirs"));
    git(&work, &["reset", "-q", "--soft", "HEAD~1"]);

    git(&work, &["config", "switchboard.untrusted", "true"]);
    let refused = behavior_dir(&home, &work);
    assert_eq!(refused.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&refused.stderr).contains("`switchboard try --sealed`"));
    assert!(refused.stdout.is_empty());
}

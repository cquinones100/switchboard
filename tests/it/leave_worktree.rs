// A landing's end in a pane: `switchboard item-done`, run by the Claude that
// works in the worktree, leaves the worktree to `switchboard respawn`, which
// checks it again, ends that Claude, removes it and resumes the conversation
// in the main clone. The Claudes are shell scripts reporting where they work
// with a hook, as Claude Code's hooks do.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

use serde_json::json;

use crate::agent::hook;
use crate::common::{self, TestClient, TestServer};

fn git(dir: &Path, args: &[&str]) -> String {
    switchboard::worktree::git(dir, args).unwrap_or_else(|e| panic!("git {args:?}: {e:#}"))
}

/// A server, a main clone and a worktree on `work` whose commit is on
/// origin's main, with a stand-in Claude working in the worktree.
struct Landed {
    client: TestClient,
    server: TestServer,
    main: PathBuf,
    tree: PathBuf,
    pane: String,
}

fn wait(what: &str, server: &TestServer, done: impl Fn() -> bool) {
    let until = common::deadline(Duration::from_secs(20));
    while !done() {
        assert!(Instant::now() < until, "{what}: {}", server.log());
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// A Claude that ends as soon as it is hung up.
const ENDS_AT_ONCE: &str = "echo first-claude; while :; do sleep 0.1; done";

fn landed() -> Landed {
    landed_with(ENDS_AT_ONCE)
}

/// `landed`, its Claude the shell script `first_claude`.
fn landed_with(first_claude: &str) -> Landed {
    let server = TestServer::start();
    let mut client = server.attach(120, 30);
    client.wait_text("$");
    let dir = server.dir.path().canonicalize().unwrap();
    let resumed = "#!/bin/sh\necho \"$@\" >> \"$HOME/resumed\"\n";
    common::stand_in::install(&server.home.join("bin/claude"), resumed);
    let (origin, main) = (dir.join("origin.git"), dir.join("app"));
    let commit = ["commit", "-q", "--allow-empty", "-m"];
    let as_someone = ["-c", "user.name=t", "-c", "user.email=t@example.com"];
    let commit = |at: &Path, message: &str| {
        git(at, &[&as_someone[..], &commit[..], &[message]].concat());
    };
    std::fs::create_dir_all(&main).unwrap();
    git(
        &dir,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    git(&main, &["init", "-q", "-b", "main"]);
    commit(&main, "one");
    git(
        &main,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    git(&main, &["push", "-q", "-u", "origin", "main"]);
    let tree = main.join(".claude/worktrees/work");
    let path = tree.to_str().unwrap();
    git(&main, &["worktree", "add", "-q", "-b", "work", path]);
    commit(&tree, "the work");
    git(&tree, &["push", "-q", "origin", "HEAD:main"]);

    let out = server.ok(&["new-tab", "-d", "-c", path, "--", "sh", "-c", first_claude]);
    let pane = out.split_whitespace().nth(1).unwrap().to_string();
    let landed = Landed {
        client,
        server,
        main,
        tree,
        pane,
    };
    wait("the first Claude", &landed.server, || {
        landed.screen().contains("first-claude")
    });
    landed
}

impl Landed {
    fn screen(&self) -> String {
        self.server.ok(&["capture-pane", "-t", &self.pane])
    }

    /// The Claude in the pane says it works in the worktree.
    fn claude_works_here(&self) {
        hook(
            &self.server,
            &self.pane,
            "UserPromptSubmit",
            json!({ "session_id": "abc", "cwd": self.tree }),
        );
    }

    /// `switchboard <args>` run in `dir` by the pane's Claude.
    fn by_claude(&self, dir: &Path, args: &[&str]) -> Output {
        self.command(dir, args)
            .env("CLAUDE_CODE_SESSION_ID", "abc")
            .output()
            .unwrap()
    }

    fn command(&self, dir: &Path, args: &[&str]) -> Command {
        let mut cmd = self.server.binary(args);
        cmd.current_dir(dir)
            .env("SWITCHBOARD", self.server.socket())
            .env("SWITCHBOARD_PANE", &self.pane)
            .env_remove("CLAUDE_CODE_SESSION_ID");
        cmd
    }

    fn respawn(&self) -> Output {
        let main = self.main.to_str().unwrap();
        self.by_claude(
            &self.tree,
            &["respawn", "-c", main, "claude", "--resume", "abc"],
        )
    }

    /// Whether the conversation was resumed.
    fn resumed(&self) -> bool {
        std::fs::read_to_string(self.server.home.join("resumed"))
            .is_ok_and(|ran| ran.contains("--resume abc"))
    }

    fn branch_is_there(&self) -> bool {
        switchboard::worktree::branch_exists(&self.main, "work")
    }

    fn cwd(&self) -> String {
        let list = self.server.list();
        let tabs = list["sessions"][0]["tabs"].as_array().unwrap().clone();
        tabs.iter()
            .flat_map(|t| t["panes"].as_array().unwrap())
            .find(|p| p["id"] == self.pane.as_str())
            .map(|p| p["cwd"].as_str().unwrap_or_default().to_string())
            .unwrap_or_default()
    }
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

const DONE: &[&str] = &["item-done", "--says", "It works."];

#[test]
fn the_restart_removes_the_worktree_its_claude_worked_in() {
    let l = landed();
    l.claude_works_here();
    let out = l.by_claude(&l.tree, DONE);
    assert!(out.status.success(), "{}", text(&out));
    assert!(
        text(&out).contains("left for the restart:"),
        "{}",
        text(&out)
    );
    assert!(l.tree.exists() && l.branch_is_there());

    // A file changed since stops the restart, and the Claude goes on.
    std::fs::write(l.tree.join("late.txt"), "late\n").unwrap();
    let out = l.respawn();
    assert_eq!(out.status.code(), Some(1), "{}", text(&out));
    assert!(text(&out).contains("late.txt"), "{}", text(&out));
    assert!(l.tree.exists() && l.screen().contains("first-claude"));

    std::fs::remove_file(l.tree.join("late.txt")).unwrap();
    let out = l.respawn();
    assert!(out.status.success(), "{}", text(&out));
    wait("the worktree and its branch gone", &l.server, || {
        !l.tree.exists() && !l.branch_is_there()
    });
    wait("the pane in the main clone", &l.server, || {
        l.cwd() == l.main.to_string_lossy() && l.resumed()
    });
    let kept = l.server.ok(&["show", "-t", &l.pane, "@cleared_worktree"]);
    assert_eq!(kept.trim(), "");
}

#[test]
fn a_removal_that_fails_says_so_and_the_conversation_resumes_all_the_same() {
    let mut l = landed();
    l.claude_works_here();
    let out = l.by_claude(&l.tree, DONE);
    assert!(out.status.success(), "{}", text(&out));
    // A locked worktree, which git won't remove, still passes the check.
    let tree = l.tree.to_str().unwrap();
    git(&l.main, &["worktree", "lock", tree]);
    let out = l.respawn();
    assert!(out.status.success(), "{}", text(&out));
    l.client.wait_text("Kept the worktree work");
    // Kept in Notifications too, for one who wasn't there.
    l.client.type_text("\x1b");
    l.server.ok(&["press", "mission-notifications"]);
    l.client.wait_text("Kept the worktree work");
    wait("the pane in the main clone", &l.server, || {
        l.cwd() == l.main.to_string_lossy() && l.resumed()
    });
    assert!(l.tree.exists() && l.branch_is_there());
}

#[test]
fn a_pane_closed_during_the_removal_has_it_finished_and_resumes_nothing() {
    let l =
        landed_with("trap 'sleep 2; exit 0' HUP; echo first-claude; while :; do sleep 0.1; done");
    l.claude_works_here();
    let out = l.by_claude(&l.tree, DONE);
    assert!(out.status.success(), "{}", text(&out));
    let out = l.respawn();
    assert!(out.status.success(), "{}", text(&out));
    wait("the removal waiting", &l.server, || {
        l.screen().contains("Removing the worktree work")
    });
    assert!(l.tree.exists(), "its Claude hasn't ended yet");
    l.server.ok(&["kill-pane", "-t", &l.pane]);
    wait("the worktree and its branch gone", &l.server, || {
        !l.tree.exists() && !l.branch_is_there()
    });
    common::stay();
    assert!(!l.resumed(), "no Claude started with no pane to show it");
}

#[test]
fn item_done_removes_the_worktree_itself_where_no_restart_follows() {
    // Run by you in a shell, with a Claude in the pane or not.
    let l = landed();
    l.claude_works_here();
    let out = l.command(&l.tree, DONE).output().unwrap();
    assert!(text(&out).contains("removed:"), "{}", text(&out));
    assert!(!l.tree.exists() && !l.branch_is_there());

    // Given a worktree its Claude doesn't work in.
    let l = landed();
    hook(
        &l.server,
        &l.pane,
        "UserPromptSubmit",
        json!({ "session_id": "abc", "cwd": l.tree }),
    );
    let other = l.main.join(".claude/worktrees/other");
    let path = other.to_str().unwrap();
    git(&l.main, &["worktree", "add", "-q", "-b", "other", path]);
    let out = l.by_claude(&l.tree, &[DONE, &[path]].concat());
    assert!(text(&out).contains("removed:"), "{}", text(&out));
    assert!(!other.exists() && l.tree.exists());
}

#[test]
fn a_command_typed_in_a_pane_clears_no_worktree() {
    let l = landed();
    l.claude_works_here();
    let cleared = json!({ "tree": l.tree, "main": l.main, "branch": "work", "head": "x" });
    let cleared = cleared.to_string();
    for args in [
        vec!["clear-worktree", &cleared],
        vec!["set", "-t", &l.pane, "@cleared_worktree", &cleared],
    ] {
        let (code, _, err) = l.server.typed_in(&l.pane, &args);
        assert_eq!(code, 1, "{args:?}: {err}");
    }
    let kept = l.server.ok(&["show", "-t", &l.pane, "@cleared_worktree"]);
    assert_eq!(kept.trim(), "");
}

//! `switchboard land-lock`'s commands, run as the skills run them, in
//! worktrees of a temporary repository with a temporary HOME: the
//! landing's phase, set on a pane of a test server of its own; `switchboard
//! landing`; `squash`; Switchboard's merge queue's `queue-pr`; and
//! `open-pr`, onto the default branch or the branch `wt --target`
//! recorded.

use crate::common;

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::Duration;

use common::{BIN, TempDir, TestServer};
use serde_json::json;

/// A repository with a commit, in `tmp/repo`.
fn repo(tmp: &Path) -> PathBuf {
    let repo = tmp.join("repo");
    git(tmp, &["init", "-q", repo.to_str().unwrap()]);
    git(&repo, &["symbolic-ref", "HEAD", "refs/heads/main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    repo
}

fn git(cwd: &Path, args: &[&str]) {
    let out = Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@e")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@e")
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A worktree of `repo` on a branch of its own, with a Claude session in it.
#[cfg(feature = "merge-queue")]
fn worktree(home: &Path, repo: &Path, at: &Path, name: &str) -> PathBuf {
    let dir = at.join(name);
    git(
        repo,
        &["worktree", "add", "-q", "-b", name, dir.to_str().unwrap()],
    );
    session(home, name, &dir);
    dir
}

/// A running Claude session in `dir`, as Claude Code records one: this
/// test's own process stands in for it.
#[cfg(feature = "merge-queue")]
fn session(home: &Path, name: &str, dir: &Path) {
    let sessions = home.join(".claude/sessions");
    std::fs::create_dir_all(&sessions).unwrap();
    std::fs::write(
        sessions.join(format!("{name}.json")),
        json!({ "sessionId": name, "cwd": dir, "pid": std::process::id() }).to_string(),
    )
    .unwrap();
}

/// `land-lock` run in `cwd` outside any pane or Claude session, as a
/// command to add to.
fn land_lock(home: &Path, cwd: &Path, args: &[&str]) -> Command {
    let mut command = Command::new(BIN);
    command
        .arg("land-lock")
        .args(args)
        .current_dir(cwd)
        .env("HOME", home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("LAND_LOCK_POLL", "0.1")
        .env_remove("SWITCHBOARD")
        .env_remove("SWITCHBOARD_PANE")
        .env_remove("CLAUDE_CODE_SESSION_ID")
        .stdin(Stdio::null());
    command
}

#[cfg(feature = "merge-queue")]
fn lock(home: &Path, cwd: &Path, args: &[&str]) -> Output {
    land_lock(home, cwd, args).output().unwrap()
}

fn code(out: &Output) -> i32 {
    out.status.code().unwrap_or(-1)
}

fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn the_landing_s_phase_marks_the_pane_with_its_step_and_queue_and_clean_s_loop() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_for("a prompt", |s| s.iter().any(|l| l.contains('$')));
    let list = server.list();
    let pane = list["sessions"][0]["tabs"][0]["panes"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    let repo = repo(server.dir.path());
    let phase = |cwd: &Path, words: &[&str], inside: bool| {
        let mut cmd = Command::new(BIN);
        cmd.arg("land-lock")
            .arg("phase")
            .args(words)
            .current_dir(cwd)
            .env("HOME", &server.home)
            .env("SWITCHBOARD_STATE_DIR", &server.state)
            .env_remove("SWITCHBOARD")
            .env_remove("SWITCHBOARD_PANE")
            .stdin(Stdio::null());
        if inside {
            cmd.env("SWITCHBOARD", server.socket())
                .env("SWITCHBOARD_PANE", &pane);
        }
        cmd.status().unwrap().code()
    };
    let shown = || {
        let p = server.ok(&["show", "-t", &pane, "@agent_phase"]);
        let l = server.ok(&["show", "-t", &pane, "@agent_loop"]);
        format!("{}|{}", p.trim(), l.trim())
    };

    assert_eq!(
        phase(&repo, &["waiting", "for", "the", "landing  lock"], true),
        Some(0)
    );
    assert_eq!(shown(), "waiting for the landing lock|queue");
    // Cleared last, after the cleanup has removed the worktree: from outside
    // a repository.
    assert_eq!(phase(server.dir.path(), &[], true), Some(0));
    assert_eq!(shown(), "|queue", "the step cleared, the loop kept");
    assert_eq!(
        phase(&repo, &["testing"], false),
        Some(0),
        "outside Switchboard it does nothing"
    );
    assert_eq!(shown(), "|queue");
    std::thread::sleep(Duration::from_millis(10));
}

/// `switchboard landing`, as queue-and-clean asks it how a repository lands.
fn landing(home: &Path, dir: &Path, args: &[&str]) -> Output {
    Command::new(BIN)
        .arg("landing")
        .args(args)
        .arg(dir)
        .env("HOME", home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env_remove("SWITCHBOARD")
        .env_remove("SWITCHBOARD_PANE")
        .env_remove("SWITCHBOARD_STATE_DIR")
        .env_remove("SWITCHBOARD_SETTINGS")
        .env_remove("NOTES_DIR")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

// A branch `wt` opened for a note's item: `landing --json` names the
// default branch, the note and the item, and whether the change is already
// on the default branch, which a squash of it landed there by other means
// makes it.
#[test]
fn landing_names_the_default_branch_note_item_and_whether_it_has_landed() {
    let tmp = TempDir::new("landing-names");
    let home = tmp.path();
    let repo = repo(home);
    let origin = home.join("origin.git");
    git(home, &["init", "-q", "--bare", origin.to_str().unwrap()]);
    // Origin named as GitHub's, git reaching it where it is.
    let github = "https://github.com/acme/thing.git";
    git(&repo, &["remote", "add", "origin", github]);
    git(
        &repo,
        &[
            "config",
            &format!("url.{}.insteadOf", origin.to_str().unwrap()),
            github,
        ],
    );
    git(&repo, &["push", "-q", "origin", "main"]);
    git(&repo, &["fetch", "-q", "origin"]);
    git(&repo, &["remote", "set-head", "origin", "main"]);
    let own = home.join(".config/switchboard");
    std::fs::create_dir_all(&own).unwrap();
    std::fs::write(own.join("settings.json"), r#"{"github": false}"#).unwrap();
    std::fs::write(
        own.join("repos.json"),
        r#"{"acme/thing": {"lands": "auto-merge"}}"#,
    )
    .unwrap();
    let notes = home.join("Notes");
    std::fs::create_dir_all(&notes).unwrap();
    std::fs::write(
        notes.join("Work.md"),
        "# Work\n\n- [ ] FEAT: Do the thing\n\n<!-- note-id: n-0123456789ab -->\n",
    )
    .unwrap();
    let tree = home.join("tree");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "note/do-the-thing",
            tree.to_str().unwrap(),
        ],
    );
    git(
        &repo,
        &[
            "config",
            "branch.note/do-the-thing.wtnItem",
            "n-0123456789ab: FEAT: Do the thing",
        ],
    );
    std::fs::write(tree.join("thing.txt"), "done\n").unwrap();
    git(&tree, &["add", "thing.txt"]);
    git(&tree, &["commit", "-q", "-m", "Do the thing"]);
    let json_of = || -> serde_json::Value {
        let out = landing(home, &tree, &["--json"]);
        assert_eq!(code(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
        serde_json::from_str(&stdout(&out)).unwrap()
    };

    let all = json_of();
    assert_eq!(all["defaultBranch"], "main");
    assert!(
        all["note"].as_str().unwrap().ends_with("Notes/Work.md"),
        "{}",
        all["note"]
    );
    assert_eq!(all["item"], "FEAT: Do the thing");
    assert!(
        all.get("ciBranch").is_none(),
        "no CI branch of a landing's own"
    );
    assert_eq!(all["alreadyLanded"], false, "main lacks the change");

    // The change landed on main as a commit of its own, as a squash does.
    std::fs::write(repo.join("thing.txt"), "done\n").unwrap();
    git(&repo, &["add", "thing.txt"]);
    git(&repo, &["commit", "-q", "-m", "Squashed: do the thing"]);
    git(&repo, &["push", "-q", "origin", "main"]);
    git(&repo, &["fetch", "-q", "origin"]);
    assert_eq!(json_of()["alreadyLanded"], true);

    // A branch `wt` didn't open names no note or item.
    let plain = landing(home, &repo, &["--json"]);
    let plain: serde_json::Value = serde_json::from_str(&stdout(&plain)).unwrap();
    assert_eq!(
        (&plain["note"], &plain["item"]),
        (&serde_json::Value::Null, &serde_json::Value::Null)
    );
}

#[test]
fn landing_says_the_one_way_a_repository_lands_and_nothing_when_none_is_set_or_it_was_direct() {
    let tmp = TempDir::new("landing");
    let home = tmp.path();
    let repo = repo(home);
    git(
        &repo,
        &["remote", "add", "origin", "git@github.com:acme/direct.git"],
    );
    let own = home.join(".config/switchboard");
    std::fs::create_dir_all(&own).unwrap();
    // Nothing asks GitHub here: the github setting is off.
    std::fs::write(own.join("settings.json"), r#"{"github": false}"#).unwrap();
    std::fs::write(
        own.join("repos.json"),
        r#"{"acme/direct": {"lands": "auto-merge"}}"#,
    )
    .unwrap();
    let out = landing(home, &repo, &[]);
    assert_eq!(code(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
    let text = stdout(&out);
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("auto-merge"));
    let rest: serde_json::Value = serde_json::from_str(lines.next().unwrap()).unwrap();
    assert_eq!(rest["source"], "repos.json");
    assert!(rest.get("direct").is_none(), "no direct landing's steps");
    let json_of =
        |out: Output| -> serde_json::Value { serde_json::from_str(&stdout(&out)).unwrap() };
    let all = json_of(landing(home, &repo, &["--json"]));
    assert_eq!(all["lands"], "auto-merge");
    assert_eq!(all["steps"][0], "review");
    assert!(all.get("landing").is_none(), "no pr or direct of old");

    // A repository still set to land direct names Settings' row.
    std::fs::write(
        own.join("repos.json"),
        r#"{"acme/direct": {"lands": "direct", "test": "npm test"}}"#,
    )
    .unwrap();
    let direct = landing(home, &repo, &["--json"]);
    assert_eq!(code(&direct), 1, "the direct landing is gone");
    let said = String::from_utf8_lossy(&direct.stderr);
    assert!(
        said.contains("direct landing") && said.contains("Settings' Repositories"),
        "{said}"
    );

    std::fs::write(
        own.join("repos.json"),
        r#"{"acme/direct": {"lands": "service", "serviceLabel": "merge-ready", "serviceCheck": "mergebot"}}"#,
    )
    .unwrap();
    let all = json_of(landing(home, &repo, &["--json"]));
    assert_eq!(all["lands"], "service");
    assert_eq!(
        all["service"],
        json!({ "label": "merge-ready", "comment": null, "check": "mergebot" })
    );

    std::fs::write(
        own.join("repos.json"),
        r#"{"acme/direct": {"tickets": "github"}}"#,
    )
    .unwrap();
    let unset = landing(home, &repo, &["--json"]);
    assert_eq!(code(&unset), 1, "nothing lands with no way set");
    let said = String::from_utf8_lossy(&unset.stderr);
    assert!(
        said.contains("acme/direct lands nothing yet") && said.contains("Settings' Repositories"),
        "{said}"
    );

    // A branch keeps the way it started landing with.
    git(&repo, &["checkout", "-qb", "work"]);
    std::fs::write(
        own.join("repos.json"),
        r#"{"acme/direct": {"lands": "auto-merge"}}"#,
    )
    .unwrap();
    let started = json_of(landing(home, &repo, &["--json", "--start"]));
    assert_eq!(started["lands"], "auto-merge");
    let kept = Command::new("git")
        .args(["config", "branch.work.wtnLands"])
        .current_dir(&repo)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&kept.stdout).trim(), "auto-merge");
    std::fs::write(
        own.join("repos.json"),
        r#"{"acme/direct": {"lands": "github-queue"}}"#,
    )
    .unwrap();
    let after = json_of(landing(home, &repo, &["--json"]));
    assert_eq!(
        (&after["lands"], &after["source"], &after["set"]),
        (
            &json!("auto-merge"),
            &json!("branch"),
            &json!("github-queue")
        ),
        "the old way finishes; the next landing goes the new way"
    );

    std::fs::write(own.join("repos.json"), "{ broken").unwrap();
    let broken = landing(home, &repo, &[]);
    assert_eq!(code(&broken), 1, "a repos.json that can't be read stops it");

    // A repository with no GitHub remote names Settings' row too.
    let common = repo.join(".git").canonicalize().unwrap();
    std::fs::write(
        own.join("repos.json"),
        json!({ common.to_str().unwrap(): { "lands": "auto-merge" } }).to_string(),
    )
    .unwrap();
    git(
        &repo,
        &[
            "remote",
            "set-url",
            "origin",
            "git@gitlab.com:acme/direct.git",
        ],
    );
    let elsewhere = landing(home, &repo, &[]);
    assert_eq!(code(&elsewhere), 1, "no GitHub remote");
    let said = String::from_utf8_lossy(&elsewhere.stderr);
    assert!(
        said.contains("no GitHub remote") && said.contains("Settings' Repositories"),
        "{said}"
    );
}

/// A repository landing through a PR by GitHub's auto-merge, its origin
/// named as GitHub's and reached in a bare repository, with a worktree
/// `one` holding a commit to land and a clean review recorded for it; and a
/// test server whose first pane the push runs from, as a tab's Claude runs
/// it.
struct Landing {
    server: TestServer,
    _client: common::TestClient,
    origin: PathBuf,
    repo: PathBuf,
    one: PathBuf,
    tab: String,
    pane: String,
    /// What `run` adds to each command's environment.
    env: std::cell::RefCell<Vec<(&'static str, String)>>,
}

impl Landing {
    fn new() -> Landing {
        let server = TestServer::start();
        common::write_settings(
            &server.home,
            json!({ "tips": false, "github": false, "autopilot_landing_notices": false }),
        );
        let home = server.home.clone();
        let origin = home.join("origin.git");
        git(&home, &["init", "-q", "--bare", origin.to_str().unwrap()]);
        let repo = repo(&home).canonicalize().unwrap();
        let github = "https://github.com/acme/switchboard.git";
        git(&repo, &["remote", "add", "origin", github]);
        git(
            &repo,
            &[
                "config",
                &format!("url.{}.insteadOf", origin.to_str().unwrap()),
                github,
            ],
        );
        git(&repo, &["push", "-q", "origin", "main"]);
        git(&repo, &["remote", "set-head", "origin", "main"]);
        std::fs::write(
            home.join(".config/switchboard/repos.json"),
            r#"{"acme/switchboard": {"lands": "auto-merge"}}"#,
        )
        .unwrap();
        let one = home.join("one");
        git(
            &repo,
            &["worktree", "add", "-q", "-b", "one", one.to_str().unwrap()],
        );
        let one = one.canonicalize().unwrap();
        std::fs::write(one.join("feature.txt"), "a feature\n").unwrap();
        git(&one, &["add", "feature.txt"]);
        git(&one, &["commit", "-q", "-m", "Add the feature"]);
        let mut client = server.attach(140, 36);
        client.wait_for("a prompt", |s| s.iter().any(|l| l.contains('$')));
        let list = server.list();
        let tab = list["sessions"][0]["tabs"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let pane = list["sessions"][0]["tabs"][0]["panes"][0]["id"]
            .as_str()
            .unwrap()
            .to_string();
        let landing = Landing {
            server,
            _client: client,
            origin,
            repo,
            one,
            tab,
            pane,
            env: Default::default(),
        };
        landing.record_review();
        let tested = landing.run(&["land-lock", "record", "tests", r#"{"ok":true}"#]);
        assert_eq!(code(&tested), 0);
        landing
    }

    /// Makes the worktree Switchboard's clone, as `dev::is_switchboard_clone`
    /// reads one, where alone leak-check runs: its sources beside the
    /// change (not committed, so the change stays the one reviewed), its
    /// origin named as GitHub's already.
    fn as_switchboard(&self) {
        std::fs::write(
            self.one.join("Cargo.toml"),
            "[package]\nname = \"switchboard\"\n",
        )
        .unwrap();
        for dir in ["assets/skills", "src/mux"] {
            std::fs::create_dir_all(self.one.join(dir)).unwrap();
        }
    }

    /// This program run in the worktree from the test server's pane.
    fn run(&self, args: &[&str]) -> Output {
        Command::new(BIN)
            .args(args)
            .current_dir(&self.one)
            .env("HOME", &self.server.home)
            .env("SWITCHBOARD_STATE_DIR", &self.server.state)
            .env("SWITCHBOARD", self.server.socket())
            .env("SWITCHBOARD_PANE", &self.pane)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@e")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@e")
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .envs(self.env.borrow().clone())
            .stdin(Stdio::null())
            .output()
            .unwrap()
    }

    /// Two clean rounds of the worktree's change, the second confirming, by
    /// a stand-in Claude, which codex-review records.
    fn record_review(&self) {
        let bin = self.server.home.join("bin");
        common::stand_in::Claude::new()
            .answer(
                r#"cat >/dev/null; echo '{"structured_output":{"summary":"ok","findings":[]}}'"#,
            )
            .install(&bin);
        for args in [&[][..], &["--include-low"][..]] {
            let out = Command::new(BIN)
                .args(["codex-review", "--reviewer", "claude", "--no-rules"])
                .args(args)
                .current_dir(&self.one)
                .env("HOME", &self.server.home)
                .env("SWITCHBOARD_STATE_DIR", &self.server.state)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("PATH", common::stand_in::path_with_gh(&bin))
                .env_remove("SWITCHBOARD")
                .env_remove("SWITCHBOARD_PANE")
                .stdin(Stdio::null())
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
        let recorded = self.run(&["codex-review", "--recorded"]);
        assert_eq!(
            code(&recorded),
            0,
            "{}",
            String::from_utf8_lossy(&recorded.stderr)
        );
    }
}

fn rev(dir: &Path, what: &str) -> String {
    let out = Command::new("git")
        .args(["rev-parse", what])
        .current_dir(dir)
        .output()
        .unwrap();
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

/// `land-lock squash` run in `repo` with `args`.
fn squash(home: &Path, repo: &Path, args: &[&str]) -> Output {
    let mut command = land_lock(home, repo, &["squash"]);
    command
        .args(args)
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@e")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@e");
    command.output().unwrap()
}

fn commit_file(repo: &Path, name: &str) {
    std::fs::write(repo.join(name), format!("{name}\n")).unwrap();
    git(repo, &["add", name]);
    git(repo, &["commit", "-q", "-m", name]);
}

/// The clean review the review loop records, for HEAD on `base`.
fn record_review(home: &Path, repo: &Path, base: &str) {
    let patch = Command::new(BIN)
        .args(["codex-review", "--patch-id", base, "HEAD"])
        .current_dir(repo)
        .env("HOME", home)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    assert!(
        patch.status.success(),
        "{}",
        String::from_utf8_lossy(&patch.stderr)
    );
    let record = repo
        .join(rev(repo, "--absolute-git-dir"))
        .join("review-loop-clean");
    std::fs::write(
        record,
        format!(
            "{} {} {}\n",
            rev(repo, "HEAD"),
            rev(repo, base),
            String::from_utf8_lossy(&patch.stdout).trim()
        ),
    )
    .unwrap();
}

#[test]
fn squash_folds_the_branch_into_one_commit_and_moves_the_review_only_when_safe() {
    let tmp = TempDir::new("land-squash");
    let home = tmp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let repo = repo(tmp.path());
    let base = rev(&repo, "HEAD");
    for name in ["a", "b", "c"] {
        commit_file(&repo, name);
    }
    let message = tmp.path().join("message.txt");
    std::fs::write(&message, "One feature\n\nWhat it does.\n").unwrap();
    let message = message.to_str().unwrap();

    // Commits not under your git email are someone else's, whose commit
    // hooks it won't run.
    let out = squash(&home, &repo, &["--message-file", message, "--onto", &base]);
    assert_eq!(code(&out), 1);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("isn't yours"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    git(&repo, &["config", "user.email", "t@e"]);

    // Something uncommitted refuses, changing nothing, untracked files
    // included even where status hides them.
    git(&repo, &["config", "status.showUntrackedFiles", "no"]);
    let head = rev(&repo, "HEAD");
    std::fs::write(repo.join("d"), "d\n").unwrap();
    let out = squash(&home, &repo, &["--message-file", message, "--onto", &base]);
    assert_eq!(code(&out), 1, "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(rev(&repo, "HEAD"), head);
    std::fs::remove_file(repo.join("d")).unwrap();

    // A commit after the reviewed one refuses.
    record_review(&home, &repo, &base);
    commit_file(&repo, "late");
    let out = squash(&home, &repo, &["--message-file", message, "--onto", &base]);
    assert_eq!(code(&out), 1);
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("past the reviewed commit"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    git(&repo, &["reset", "-q", "--hard", "HEAD^"]);

    // Three commits become one of the same tree, the review moved to it.
    let tree = rev(&repo, "HEAD^{tree}");
    let out = squash(&home, &repo, &["--message-file", message, "--onto", &base]);
    assert_eq!(code(&out), 0, "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(rev(&repo, "HEAD^"), base);
    assert_eq!(rev(&repo, "HEAD^{tree}"), tree);
    let record = repo
        .join(rev(&repo, "--absolute-git-dir"))
        .join("review-loop-clean");
    let recorded = std::fs::read_to_string(&record).unwrap();
    assert!(recorded.starts_with(&rev(&repo, "HEAD")), "{recorded}");
    let backup = format!("backup/pre-squash-{}", &head[..7]);
    assert_eq!(rev(&repo, &backup), head, "the backup is the commit before");
    // The review moved, so the hooks below fold commits no review covers.
    std::fs::remove_file(&record).unwrap();

    // A commit hook that stages a change and fails has the backup restored.
    commit_file(&repo, "e");
    let before = rev(&repo, "HEAD");
    let hook = repo.join(".git/hooks/pre-commit");
    std::fs::write(
        &hook,
        "#!/bin/sh\necho x > a && git add a && echo hook says no && exit 1\n",
    )
    .unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let out = squash(&home, &repo, &["--message-file", message, "--onto", &base]);
    assert_eq!(code(&out), 1, "{}", String::from_utf8_lossy(&out.stdout));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("the commit failed")
            && String::from_utf8_lossy(&out.stderr).contains("hook says no"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(rev(&repo, "HEAD"), before);
    assert_eq!(std::fs::read_to_string(repo.join("a")).unwrap(), "a\n");
    let dirty = Command::new("git")
        .args(["status", "--porcelain", "--untracked-files=all"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        dirty.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&dirty.stdout)
    );

    // A commit hook that changes the tree has the backup restored.
    std::fs::write(&hook, "#!/bin/sh\necho x > extra && git add extra\n").unwrap();
    std::fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
    let out = squash(&home, &repo, &["--message-file", message, "--onto", &base]);
    assert_eq!(code(&out), 1, "{}", String::from_utf8_lossy(&out.stdout));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("tree differs"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(rev(&repo, "HEAD"), before);
    assert!(!repo.join("extra").exists());
    std::fs::remove_file(&hook).unwrap();

    // Once pushed, the backups go.
    let out = squash(&home, &repo, &["--drop-backup"]);
    assert_eq!(code(&out), 0);
    let left = Command::new("git")
        .args(["branch", "--list", "backup/*"])
        .current_dir(&repo)
        .output()
        .unwrap();
    assert!(
        left.stdout.is_empty(),
        "{}",
        String::from_utf8_lossy(&left.stdout)
    );
}

#[cfg(feature = "merge-queue")]
#[test]
fn queue_pr_keeps_order_across_worktrees_and_refuses_a_pr_twice() {
    let tmp = TempDir::new("land-lock-prs");
    let home = tmp.path();
    common::write_settings(home, json!({}));
    let repo = repo(home);
    let one = worktree(home, &repo, home, "one");
    let two = worktree(home, &repo, home, "two");

    let first = lock(home, &one, &["queue-pr", "12"]);
    assert_eq!(
        (code(&first), stdout(&first)),
        (0, "queued 1 of 1\n".into())
    );
    let second = lock(home, &two, &["queue-pr", "#7"]);
    assert_eq!(
        (code(&second), stdout(&second)),
        (0, "queued 2 of 2\n".into())
    );
    let again = lock(home, &two, &["queue-pr", "12"]);
    assert_eq!(code(&again), 3, "a PR is queued once");
    assert!(
        stdout(&again).contains("queued 1 of 2"),
        "{}",
        stdout(&again)
    );

    let queue = stdout(&lock(home, &repo, &["pr-queue"]));
    let numbers: Vec<&str> = queue
        .lines()
        .map(|l| l.split('\t').nth(1).unwrap())
        .collect();
    assert_eq!(numbers, ["#12", "#7"], "shared by every worktree, in order");
    assert!(queue.contains(&one.display().to_string()));

    assert_eq!(code(&lock(home, &one, &["move-pr", "7", "first"])), 0);
    assert_eq!(
        stdout(&lock(home, &one, &["pr-status", "7"])),
        "queued 1 of 2\n"
    );
    common::write_settings(home, json!({ "github": false }));
    assert_eq!(
        stdout(&lock(home, &one, &["pr-status", "7"])),
        "held Settings' github is off · queued 1 of 2\n",
        "with the setting off, nothing moves a queued PR"
    );
    common::write_settings(home, json!({ "github": true }));
    assert_eq!(code(&lock(home, &one, &["dequeue-pr", "7"])), 0);
    assert_eq!(code(&lock(home, &one, &["dequeue-pr", "7"])), 3);
    assert_eq!(stdout(&lock(home, &one, &["pr-status", "7"])), "none\n");
    assert_eq!(
        code(&lock(home, &one, &["queue-pr"])),
        2,
        "a number is needed"
    );
}

#[test]
fn open_pr_pushes_and_opens_the_pr_only_once_its_checks_pass() {
    use std::os::unix::fs::PermissionsExt;
    let l = Landing::new();
    // A gh that writes down how `gh pr create` was called and says the PR's
    // address, as gh does.
    let bin = l.server.home.join("open-pr-bin");
    std::fs::create_dir_all(&bin).unwrap();
    let gh = bin.join("gh");
    std::fs::write(
        &gh,
        "#!/bin/sh\n[ \"$1 $2\" = 'pr create' ] || exit 1\nprintf '%s\\n' \"$@\" > \"$HOME/gh-args\"\nprintf 'https://github.com/acme/switchboard/pull/7\\n'\n",
    )
    .unwrap();
    std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
    let body = l.server.home.join("body.md");
    std::fs::write(&body, "Add the feature.\n").unwrap();
    let open = || {
        let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
        Command::new(BIN)
            .args(["land-lock", "open-pr", "--title", "Add the feature"])
            .args(["--body-file", body.to_str().unwrap()])
            .current_dir(&l.one)
            .env("HOME", &l.server.home)
            .env("SWITCHBOARD_STATE_DIR", &l.server.state)
            .env("SWITCHBOARD", l.server.socket())
            .env("SWITCHBOARD_PANE", &l.pane)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@e")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@e")
            .env("PATH", path)
            .env_remove("CLAUDE_CODE_SESSION_ID")
            .stdin(Stdio::null())
            .output()
            .unwrap()
    };
    let on_origin = || rev(&l.origin, "refs/heads/one");

    // Not a tab that lands without asking: nothing pushed.
    let asks = open();
    assert_eq!(code(&asks), 6, "{}", String::from_utf8_lossy(&asks.stderr));
    assert!(stdout(&asks).contains("why: the tab doesn't land without asking"));
    assert!(!on_origin().starts_with(|c: char| c.is_ascii_hexdigit()));

    // leak-check finds something, in Switchboard's clone.
    l.server.ok(&["set", "-t", &l.tab, "@land", "1"]);
    l.as_switchboard();
    let words = l.server.home.join(".config/switchboard/leak-check.txt");
    std::fs::write(&words, "feature\n").unwrap();
    let leak = open();
    assert_eq!(code(&leak), 6, "{}", stdout(&leak));
    assert!(stdout(&leak).contains("leak: "), "{}", stdout(&leak));
    std::fs::remove_file(&words).unwrap();

    // Every check passes: pushed under its own name and the PR opened onto
    // the branch `wt --target` recorded, then onto the default branch.
    git(&l.repo, &["push", "-q", "origin", "main:next"]);
    git(&l.repo, &["fetch", "-q", "origin"]);
    git(&l.repo, &["branch", "-q", "--track", "next", "origin/next"]);
    git(&l.repo, &["config", "branch.one.wtnTarget", "next"]);
    let onto_target = open();
    assert_eq!(
        code(&onto_target),
        0,
        "{}{}",
        stdout(&onto_target),
        String::from_utf8_lossy(&onto_target.stderr)
    );
    let args = std::fs::read_to_string(l.server.home.join("gh-args")).unwrap();
    assert!(args.contains("--base\nnext\n"), "{args}");
    git(&l.repo, &["config", "--unset", "branch.one.wtnTarget"]);
    let opened = open();
    assert_eq!(
        code(&opened),
        0,
        "{}{}",
        stdout(&opened),
        String::from_utf8_lossy(&opened.stderr)
    );
    assert_eq!(
        stdout(&opened),
        "#7\nhttps://github.com/acme/switchboard/pull/7\n"
    );
    assert_eq!(on_origin(), rev(&l.one, "HEAD"), "pushed");
    let args = std::fs::read_to_string(l.server.home.join("gh-args")).unwrap();
    assert!(
        args.contains("--head\nacme:one\n") && args.contains("--base\nmain\n"),
        "{args}"
    );
    assert!(args.contains("--title\nAdd the feature\n"), "{args}");

    // A commit after the review: no longer the change it found clean.
    std::fs::write(l.one.join("feature.txt"), "a feature, fixed\n").unwrap();
    git(&l.one, &["commit", "-q", "-am", "Fix the feature"]);
    let stale = open();
    assert_eq!(code(&stale), 6, "{}", stdout(&stale));
    assert!(stdout(&stale).contains("isn't the one the review found clean"));
    assert_ne!(on_origin(), rev(&l.one, "HEAD"), "nothing pushed");
}

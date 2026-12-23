//! Landed worktrees removed on their own (src/worktree_sweep): a tab closed
//! in a worktree whose work is on the default branch takes the worktree
//! with it, its branch kept; with Settings' `sweep_landed_worktrees` off,
//! it stays.

use crate::common;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use common::TestServer;

/// Runs git in `cwd`, with none of your own config.
fn git(cwd: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new("git")
        .args(args)
        .current_dir(cwd)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@e")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@e")
        .output()
        .unwrap();
    assert!(out.status.success(), "git {args:?}: {out:?}");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// A clone of a bare origin with main pushed, and a worktree under its
/// `.claude/worktrees` on a branch with nothing main lacks, git last used
/// in it two hours ago.
fn landed_worktree(server: &TestServer) -> (PathBuf, PathBuf) {
    let top = server.dir.path();
    let origin = top.join("origin.git");
    let repo = top.join("repo");
    git(
        top,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    git(
        top,
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            repo.to_str().unwrap(),
        ],
    );
    git(&repo, &["checkout", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    git(&repo, &["push", "-q", "origin", "main"]);
    let tree = repo.join(".claude/worktrees/done");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "done",
            tree.to_str().unwrap(),
        ],
    );
    let own = repo.join(".git/worktrees/done");
    let then = SystemTime::now() - Duration::from_secs(2 * 60 * 60);
    for f in ["index", "HEAD", "logs/HEAD"] {
        std::fs::File::options()
            .write(true)
            .open(own.join(f))
            .unwrap()
            .set_modified(then)
            .unwrap();
    }
    (repo, tree)
}

/// Opens a tab in `tree`, waits for the server to know it is there, and
/// closes it.
fn open_and_close(server: &TestServer, tree: &Path) {
    let opened = server.ok(&["new-tab", "-d", "-c", tree.to_str().unwrap()]);
    let tab = opened.split_whitespace().next().unwrap().to_string();
    let want = tree.canonicalize().unwrap();
    let deadline = common::deadline(Duration::from_secs(10));
    loop {
        let list = server.list();
        let there = list["sessions"][0]["tabs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| {
                t["path"]
                    .as_str()
                    .and_then(|p| Path::new(p).canonicalize().ok())
                    == Some(want.clone())
            });
        if there {
            break;
        }
        assert!(Instant::now() < deadline, "the tab in the worktree: {list}");
        std::thread::sleep(Duration::from_millis(50));
    }
    server.ok(&["kill-tab", "-t", &tab]);
}

#[test]
fn a_tab_closed_in_a_landed_worktree_takes_the_worktree_and_keeps_its_branch() {
    let server = TestServer::start();
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (repo, tree) = landed_worktree(&server);
    open_and_close(&server, &tree);
    let deadline = common::deadline(Duration::from_secs(10));
    while tree.exists() {
        assert!(Instant::now() < deadline, "the landed worktree removed");
        std::thread::sleep(Duration::from_millis(50));
    }
    assert!(git(&repo, &["branch", "--list", "done"]).contains("done"));
    client.wait_text("Removed 1 landed worktree");
}

#[test]
fn with_the_setting_off_a_landed_worktree_stays() {
    let server = TestServer::start_with_settings(r#"{ "sweep_landed_worktrees": false }"#);
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (_repo, tree) = landed_worktree(&server);
    open_and_close(&server, &tree);
    // Nothing to wait on: as long as the sweep takes when it is on.
    std::thread::sleep(Duration::from_secs(2) * common::patience());
    assert!(tree.exists());
}

/// A stand-in for GitHub saying every PR asked about by number is merged.
fn github_says_merged() -> common::http::Fake {
    common::http::Fake::github("test-token", |request| {
        if request.path() != "/graphql" {
            return None;
        }
        let answer = if request.text().contains("pullRequest(number:") {
            serde_json::json!({"data": {"repository": {"pullRequest": {
                "number": 12345, "url": "https://github.com/o/r/pull/12345", "title": "t",
                "state": "MERGED", "isDraft": false, "baseRefName": "main", "headRefName": "x"
            }}}})
        } else {
            serde_json::json!({"data": {}})
        };
        Some(common::http::Reply::json(200, answer))
    })
}

/// A clone of `o/r` on GitHub, and PR 12345 checked out in the review
/// folder of the server's home, as `wtpr --untrusted` lays it out.
fn review_checkout(server: &TestServer) -> (PathBuf, PathBuf) {
    let repo = server.dir.path().join("r");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    git(
        &repo,
        &["remote", "add", "origin", "git@github.com:o/r.git"],
    );
    let tree = server.home.join(".cache/switchboard/pr-review/o-r/12345");
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "pr-review/12345",
            tree.to_str().unwrap(),
        ],
    );
    (repo, tree)
}

fn start_reviewing(settings: &str) -> (TestServer, common::http::Fake) {
    let fake = github_says_merged();
    let server = TestServer::start_with_env_and_settings(
        &[
            ("GH_TOKEN", "test-token"),
            ("SWITCHBOARD_GITHUB_GRAPHQL", &fake.graphql_url()),
            ("SWITCHBOARD_GITHUB_API", &fake.url),
        ],
        settings,
    );
    (server, fake)
}

#[test]
fn a_tab_closed_in_a_merged_prs_review_checkout_takes_it_and_its_branch() {
    let (server, _fake) = start_reviewing(r#"{ "pause_when_away": false }"#);
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (repo, tree) = review_checkout(&server);
    open_and_close(&server, &tree);
    let deadline = common::deadline(Duration::from_secs(20));
    // The sweep deletes the branch after it removes the worktree.
    let branch_left = || git(&repo, &["branch", "--list", "pr-review/*"]).contains("12345");
    while tree.exists() || branch_left() {
        assert!(
            Instant::now() < deadline,
            "the review checkout and its branch removed"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    client.wait_text("Removed the review checkout of 1 finished PR");
}

#[test]
fn with_the_setting_off_a_merged_prs_review_checkout_stays() {
    let (server, _fake) =
        start_reviewing(r#"{ "pause_when_away": false, "sweep_pr_reviews": false }"#);
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let (repo, tree) = review_checkout(&server);
    open_and_close(&server, &tree);
    // Nothing to wait on: as long as the sweep takes when it is on.
    std::thread::sleep(Duration::from_secs(3) * common::patience());
    assert!(tree.exists());
    assert!(git(&repo, &["branch", "--list", "pr-review/*"]).contains("12345"));
}

/// What the fake GitHub says merged: each branch's PR head and base.
type MergedPrs = std::sync::Arc<std::sync::Mutex<Vec<(String, String, String)>>>;

/// A stand-in for GitHub naming `main` as `o/r`'s default branch and
/// answering the REST pulls query from `merged`.
fn github_with_merged_prs(merged: MergedPrs) -> common::http::Fake {
    common::http::Fake::github("test-token", move |request| {
        if request.path() == "/graphql" && request.query().contains("defaultBranchRef") {
            return Some(common::http::Reply::json(
                200,
                serde_json::json!({"data": {"repository": {"defaultBranchRef": {"name": "main"}}}}),
            ));
        }
        if request.path() != "/repos/o/r/pulls" {
            return None;
        }
        let pulls: Vec<serde_json::Value> = merged
            .lock()
            .unwrap()
            .iter()
            .filter(|(branch, _, _)| request.target.contains(&format!("head=o%3A{branch}&")))
            .map(|(_, sha, base)| {
                serde_json::json!({
                    "merged_at": "2026-01-01T00:00:00Z",
                    "head": {"sha": sha},
                    "base": {"ref": base},
                })
            })
            .collect();
        Some(common::http::Reply::json(200, serde_json::json!(pulls)))
    })
}

/// Sets git's own files in the worktree `name` of `repo` two hours back.
fn rest(repo: &Path, name: &str) {
    let own = repo.join(".git/worktrees").join(name);
    let then = SystemTime::now() - Duration::from_secs(2 * 60 * 60);
    for f in ["index", "HEAD", "logs/HEAD"] {
        std::fs::File::options()
            .write(true)
            .open(own.join(f))
            .unwrap()
            .set_modified(then)
            .unwrap();
    }
}

#[test]
fn the_hourly_sweep_removes_a_squash_merged_prs_worktree_only_at_the_prs_head() {
    let merged: MergedPrs = Default::default();
    let fake = github_with_merged_prs(merged.clone());
    let server = TestServer::start_with_env_and_settings(
        &[
            ("GH_TOKEN", "test-token"),
            ("SWITCHBOARD_GITHUB_GRAPHQL", &fake.graphql_url()),
            ("SWITCHBOARD_GITHUB_API", &fake.url),
        ],
        r#"{ "pause_when_away": false }"#,
    );
    let mut client = server.attach(100, 30);
    client.wait_text("$");
    let top = server.dir.path();
    let origin = top.join("origin.git");
    let repo = top.join("repo");
    git(
        top,
        &[
            "init",
            "-q",
            "--bare",
            "-b",
            "main",
            origin.to_str().unwrap(),
        ],
    );
    git(
        top,
        &[
            "clone",
            "-q",
            origin.to_str().unwrap(),
            repo.to_str().unwrap(),
        ],
    );
    // Origin read as GitHub's o/r, its fetches and pushes going to the bare.
    git(
        &repo,
        &["remote", "set-url", "origin", "git@github.com:o/r.git"],
    );
    git(
        &repo,
        &[
            "config",
            &format!("url.{}.insteadOf", origin.display()),
            "git@github.com:o/r.git",
        ],
    );
    git(&repo, &["checkout", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "a\n").unwrap();
    git(&repo, &["add", "a.txt"]);
    git(&repo, &["commit", "-q", "-m", "start"]);
    git(&repo, &["push", "-q", "origin", "main"]);
    let mut trees = Vec::new();
    for (name, base) in [
        ("matching", "main"),
        ("moved", "main"),
        ("elsewhere", "release"),
    ] {
        let tree = repo.join(".claude/worktrees").join(name);
        git(
            &repo,
            &["worktree", "add", "-q", "-b", name, tree.to_str().unwrap()],
        );
        std::fs::write(tree.join("a.txt"), format!("{name}\n")).unwrap();
        git(&tree, &["commit", "-q", "-am", name]);
        git(&tree, &["push", "-q", "-u", "origin", name]);
        let sha = git(&tree, &["rev-parse", "HEAD"]).trim().to_string();
        merged.lock().unwrap().push((name.into(), sha, base.into()));
        trees.push(tree);
    }
    // A commit after its PR merged.
    std::fs::write(trees[1].join("b.txt"), "b\n").unwrap();
    git(&trees[1], &["add", "b.txt"]);
    git(&trees[1], &["commit", "-q", "-m", "after"]);
    // Main changed the same line since, so no merge leaves it as it is.
    std::fs::write(repo.join("a.txt"), "later\n").unwrap();
    git(&repo, &["commit", "-q", "-am", "later"]);
    git(&repo, &["push", "-q", "origin", "main"]);
    for name in ["matching", "moved", "elsewhere"] {
        rest(&repo, name);
    }
    // A tab closed in the main clone makes it a repository the hourly sweep
    // looks at, at once.
    open_and_close(&server, &repo);
    let deadline = common::deadline(Duration::from_secs(30));
    while trees[0].exists() {
        assert!(
            Instant::now() < deadline,
            "the matching worktree removed: {:?}",
            fake.seen()
                .iter()
                .map(|r| r.target.clone())
                .collect::<Vec<_>>()
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    client.wait_text("Removed 1 landed worktree");
    assert!(git(&repo, &["branch", "--list", "matching"]).contains("matching"));
    assert!(trees[1].exists(), "a HEAD past the PR's head is kept");
    assert!(trees[2].exists(), "a PR merged into another branch is kept");
}

/// A clone of a bare origin with main pushed, and a worktree under its
/// `.claude/worktrees` on a branch with a commit main lacks and a file
/// not yet added.
pub(crate) fn unlanded_worktree(server: &TestServer) -> (PathBuf, PathBuf) {
    let (repo, tree) = landed_worktree(server);
    std::fs::write(tree.join("a.txt"), "a\n").unwrap();
    git(&tree, &["add", "a.txt"]);
    git(&tree, &["commit", "-q", "-m", "a"]);
    std::fs::write(tree.join("new.txt"), "n\n").unwrap();
    (repo, tree)
}

/// Opens a tab in `dir`, in front, and asks to close it with the prefix's &.
fn ask_to_close(server: &TestServer, client: &mut common::TestClient, dir: &Path) {
    server.ok(&["new-tab", "-c", dir.to_str().unwrap()]);
    let want = dir.canonicalize().unwrap();
    client.wait_for("the new tab in front, in its directory", |_| {
        let list = server.list();
        let tabs = list["sessions"][0]["tabs"].as_array().unwrap().clone();
        tabs.len() == 2
            && tabs[1]["path"]
                .as_str()
                .and_then(|p| Path::new(p).canonicalize().ok())
                == Some(want.clone())
    });
    client.type_text("\x1bb&");
}

#[test]
fn closing_a_tab_in_an_unlanded_worktree_offers_to_remove_it_and_keeps_its_branch() {
    let server = TestServer::start();
    let mut client = server.attach(120, 36);
    client.wait_text("$");
    let (repo, tree) = unlanded_worktree(&server);
    ask_to_close(&server, &mut client, &tree);
    client.wait_text("Close and remove the worktree");
    client.wait_text("Removing it loses 1 untracked file");
    client.wait_text("Its branch keeps 1 commit on no remote");
    client.type_text("\x1b[B\r");
    let deadline = common::deadline(Duration::from_secs(20));
    while tree.exists() {
        assert!(Instant::now() < deadline, "the worktree removed");
        std::thread::sleep(Duration::from_millis(50));
    }
    client.wait_text("Removed the worktree done, kept its branch");
    assert!(git(&repo, &["branch", "--list", "done"]).contains("done"));
}

#[test]
fn closing_a_tab_in_the_main_clone_asks_as_before() {
    let server = TestServer::start();
    let mut client = server.attach(120, 36);
    client.wait_text("$");
    let (repo, _tree) = unlanded_worktree(&server);
    ask_to_close(&server, &mut client, &repo);
    let screen = client.wait_text("[Y/n]");
    assert!(
        screen.iter().any(|l| l.contains("Close tab 2")),
        "{screen:?}"
    );
    assert!(!screen.iter().any(|l| l.contains("remove the worktree")));
}

#[test]
fn with_the_offer_off_a_tab_in_an_unlanded_worktree_asks_as_before() {
    let server =
        TestServer::start_with_settings(r#"{ "close_tab_offers_worktree_removal": false }"#);
    let mut client = server.attach(120, 36);
    client.wait_text("$");
    let (_repo, tree) = unlanded_worktree(&server);
    ask_to_close(&server, &mut client, &tree);
    let screen = client.wait_text("[Y/n]");
    assert!(!screen.iter().any(|l| l.contains("remove the worktree")));
    client.type_text("\r");
    client.wait_for("one tab left", |_| {
        server.list()["sessions"][0]["tabs"]
            .as_array()
            .unwrap()
            .len()
            == 1
    });
    assert!(tree.exists());
}

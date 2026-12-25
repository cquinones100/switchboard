//! `wt-revive`: the worktrees no tab has open, from a repository and the
//! Claude transcripts of a temporary HOME, with no server (no tab is open)
//! and with a test server whose tab sits in one of them (left out); and its
//! cache, read back on the next look.

use crate::common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{BIN, TempDir, TestServer};
use serde_json::{Value, json};

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_AUTHOR_NAME", "t")
        .env("GIT_AUTHOR_EMAIL", "t@e")
        .env("GIT_COMMITTER_NAME", "t")
        .env("GIT_COMMITTER_EMAIL", "t@e")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A folder's name under ~/.claude/projects, as Claude Code makes it.
fn encode(dir: &Path) -> String {
    dir.to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect()
}

/// A repository with two worktrees, and a transcript of a session in the
/// first, under `home`.
fn layout(root: &Path, home: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let repo = root.join("repo");
    fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q"]);
    git(&repo, &["commit", "-q", "--allow-empty", "-m", "start"]);
    // Beside the main clone, so the session in the first is that
    // worktree's alone (one nested in the main clone counts for both).
    let one = root.join("one");
    let two = root.join("two");
    git(
        &repo,
        &["worktree", "add", "-q", "-b", "one", &one.to_string_lossy()],
    );
    git(
        &repo,
        &["worktree", "add", "-q", "-b", "two", &two.to_string_lossy()],
    );
    // Last touched a day ago, so the session's worktree is the newest.
    let day_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(86_400);
    for dir in [&repo, &two] {
        fs::File::open(dir).unwrap().set_modified(day_ago).unwrap();
    }
    let project = home.join(".claude/projects").join(encode(&one.join("src")));
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(one.join("src")).unwrap();
    let now = jiff::Timestamp::now().to_string();
    let lines = [
        json!({ "type": "user", "cwd": one.join("src"), "timestamp": now, "message": { "content": "make the thing do what it should, please" } }),
        json!({ "type": "user", "cwd": one.join("src"), "timestamp": now, "message": { "content": "yes" } }),
    ];
    fs::write(
        project.join("a.jsonl"),
        lines.map(|l| l.to_string()).join("\n"),
    )
    .unwrap();
    (repo, one, two)
}

fn run(dir: &Path, home: &Path, state: &Path, args: &[&str]) -> (i32, String, String) {
    let out = Command::new(BIN)
        .arg("wt-revive")
        .args(args)
        .current_dir(dir)
        .env("HOME", home)
        .env("SWITCHBOARD_STATE_DIR", state)
        .env_remove("SWITCHBOARD")
        .env_remove("SWITCHBOARD_PANE")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn rows(stdout: &str) -> Vec<Value> {
    stdout
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

#[test]
fn every_worktree_with_no_tab_newest_first_with_its_last_prompt() {
    let tmp = TempDir::new("wt-revive");
    let home = tmp.path().join("home");
    let (repo, one, two) = layout(tmp.path(), &home);
    let state = tmp.path().join("s");
    // Someone else's PR, checked out untrusted, which is never listed.
    let review = home.join(".cache/switchboard/pr-review/o-r/1");
    fs::create_dir_all(review.parent().unwrap()).unwrap();
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-q",
            "-b",
            "pr-review/1",
            &review.to_string_lossy(),
        ],
    );

    let (code, out, err) = run(&repo, &home, &state, &["--json"]);
    assert_eq!(code, 0, "{err}");
    let found = rows(&out);
    let mut trees: Vec<&str> = found.iter().map(|r| r["tree"].as_str().unwrap()).collect();
    assert_eq!(trees[0], one.to_str().unwrap(), "the one used last first");
    trees.sort();
    let mut every = vec![
        one.to_str().unwrap(),
        repo.to_str().unwrap(),
        two.to_str().unwrap(),
    ];
    every.sort();
    assert_eq!(
        trees, every,
        "every worktree, the main clone's included, but someone else's PR"
    );
    let first = &found[0];
    let keys: Vec<&String> = first.as_object().unwrap().keys().collect();
    assert_eq!(
        keys,
        ["when", "tree", "repo", "branch", "label", "age", "prompt"],
        "the fields in the order the Work map reads them"
    );
    assert_eq!(first["branch"], "one");
    assert_eq!(first["label"], "repo one");
    assert_eq!(first["repo"], repo.to_str().unwrap());
    assert_eq!(
        first["prompt"], "make the thing do what it should, please",
        "the last prompt that says something, not a yes"
    );
    assert!(
        found
            .iter()
            .any(|r| r["tree"] == two.to_str().unwrap()
                && r["prompt"] == "(no recent Claude session)")
    );

    let cache: Value = serde_json::from_str(
        &fs::read_to_string(home.join(".cache/wt-revive/index.json")).unwrap(),
    )
    .unwrap();
    let entry = cache["transcripts"]
        .as_object()
        .unwrap()
        .values()
        .next()
        .unwrap();
    assert_eq!(entry["facts"], 6);
    assert_eq!(entry["cwd"], one.join("src").to_str().unwrap());
    assert_eq!(entry["prompt"], "make the thing do what it should, please");

    // Plain rows: label, age and prompt, tab-separated.
    let (code, plain, _) = run(&repo, &home, &state, &[]);
    assert_eq!(code, 0);
    assert!(plain.lines().next().unwrap().starts_with("repo one\t"));

    // Outside any repository, with none in the transcripts either.
    let empty_home = tmp.path().join("empty-home");
    fs::create_dir_all(&empty_home).unwrap();
    let elsewhere = tmp.path().join("elsewhere");
    fs::create_dir_all(&elsewhere).unwrap();
    let (code, out, _) = run(&elsewhere, &empty_home, &state, &["--json"]);
    assert_eq!((code, out.as_str()), (0, ""), "--json says nothing");
    let (code, _, err) = run(&elsewhere, &empty_home, &state, &[]);
    assert_eq!(code, 1);
    assert!(err.contains("No git repositories found"));
}

#[test]
fn a_worktree_a_tab_is_open_in_is_left_out() {
    let server = TestServer::start();
    let home = server.home.clone();
    let (repo, one, two) = layout(server.dir.path(), &home);
    let mut client = server.attach(80, 24);
    client.wait_text("$");
    server.ok(&["new-tab", "-d", "-c", one.to_str().unwrap()]);
    let (code, out, err) = run(&repo, &home, &server.state, &["--json"]);
    assert_eq!(code, 0, "{err}");
    let trees: Vec<String> = rows(&out)
        .iter()
        .map(|r| r["tree"].as_str().unwrap().to_string())
        .collect();
    assert!(
        !trees.contains(&one.to_string_lossy().into_owned()),
        "{trees:?}"
    );
    assert!(trees.contains(&two.to_string_lossy().into_owned()));
}

#[test]
fn sessions_lists_each_conversation_with_its_prompt_and_turns_but_an_untrusted_one() {
    let tmp = TempDir::new("wt-revive-sessions");
    let home = tmp.path().join("home");
    let (repo, one, _) = layout(tmp.path(), &home);
    let state = tmp.path().join("s");
    let now = jiff::Timestamp::now().to_string();
    let project = home.join(".claude/projects").join(encode(&one.join("src")));
    // A session that ended in someone else's PR's worktree, and a
    // subagent's transcript, neither of them listed.
    let review = home.join(".cache/switchboard/pr-review/o-r/1");
    fs::write(
        project.join("b.jsonl"),
        json!({ "type": "user", "cwd": review, "timestamp": now, "message": { "content": "review it all now please" } }).to_string(),
    )
    .unwrap();
    fs::create_dir_all(project.join("a/subagents")).unwrap();
    fs::write(
        project.join("a/subagents/s.jsonl"),
        json!({ "type": "user", "cwd": one, "timestamp": now, "message": { "content": "a subagent's own prompt" } }).to_string(),
    )
    .unwrap();
    // One whose project's folder is gone, which claude --resume can't
    // find, listed as gone.
    let gone = home.join(".claude/projects/-gone-folder");
    fs::create_dir_all(&gone).unwrap();
    fs::write(
        gone.join("c.jsonl"),
        json!({ "type": "user", "cwd": "/gone/folder", "timestamp": now, "message": { "content": "work in a folder since removed" } }).to_string(),
    )
    .unwrap();
    // The same conversation's older transcript in another project's
    // folder, listed once.
    let other = home.join(".claude/projects").join(encode(&one));
    fs::create_dir_all(&other).unwrap();
    let old = (jiff::Timestamp::now() - jiff::SignedDuration::from_hours(1)).to_string();
    fs::write(
        other.join("a.jsonl"),
        json!({ "type": "user", "cwd": one, "timestamp": old, "message": { "content": "an older copy of it" } }).to_string(),
    )
    .unwrap();
    let (code, out, err) = run(&repo, &home, &state, &["--sessions", "--json"]);
    assert_eq!(code, 0, "{err}");
    let found = rows(&out);
    assert_eq!(found.len(), 2, "{found:?}");
    let gone = found.iter().find(|r| r["id"] == "c").unwrap();
    assert_eq!(gone["gone"], true);
    assert_eq!(gone["prompt"], "work in a folder since removed");
    let found = found.iter().filter(|r| r["id"] != "c");
    let found: Vec<_> = found.cloned().collect();
    assert_eq!(found[0]["id"], "a");
    assert!(found[0].get("gone").is_none());
    assert_eq!(found[0]["dir"], one.join("src").to_str().unwrap());
    assert_eq!(
        found[0]["prompt"],
        "make the thing do what it should, please"
    );
    assert_eq!(found[0]["turns"], 2, "both prompts you gave it");
    // Read back from the cache the same.
    let (_, again, _) = run(&repo, &home, &state, &["--sessions", "--json"]);
    assert!(rows(&again).contains(&found[0]));
    let (_, listed, _) = run(&repo, &home, &state, &["--sessions"]);
    assert_eq!(listed.lines().count(), 1, "only what resumes: {listed}");
}

#[test]
fn a_session_that_moved_up_resumes_from_the_folder_it_started_in() {
    let tmp = TempDir::new("wt-revive-resume");
    let home = tmp.path().join("home");
    let (repo, one, _) = layout(tmp.path(), &home);
    let state = tmp.path().join("s");
    let start = one.join("src");
    fs::create_dir_all(&start).unwrap();
    let encoded: String = start
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let project = home.join(".claude/projects").join(encoded);
    fs::create_dir_all(&project).unwrap();
    let now = jiff::Timestamp::now().to_string();
    let lines = [
        json!({ "type": "user", "cwd": start, "timestamp": now, "message": { "content": "start down in the sources" } }),
        json!({ "type": "user", "cwd": one, "timestamp": now, "message": { "content": "now up at the top of the worktree" } }),
    ];
    fs::write(
        project.join("moved.jsonl"),
        lines.map(|l| l.to_string()).join("\n"),
    )
    .unwrap();
    let (code, out, err) = run(&repo, &home, &state, &["--sessions", "--json"]);
    assert_eq!(code, 0, "{err}");
    let row = rows(&out).into_iter().find(|r| r["id"] == "moved").unwrap();
    assert_eq!(row["dir"], one.to_str().unwrap(), "where it ended");
    assert_eq!(
        row["resume"],
        start.to_str().unwrap(),
        "where claude --resume finds it"
    );
}

#[test]
fn a_session_that_started_in_someone_else_s_pr_is_left_out_wherever_it_ended() {
    let tmp = TempDir::new("wt-revive-untrusted-start");
    let home = tmp.path().join("home");
    let (repo, one, _) = layout(tmp.path(), &home);
    let state = tmp.path().join("s");
    let review = home.join(".cache/switchboard/pr-review/o-r/2");
    fs::create_dir_all(&review).unwrap();
    let encoded: String = review
        .to_string_lossy()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    let project = home.join(".claude/projects").join(encoded);
    fs::create_dir_all(&project).unwrap();
    let now = jiff::Timestamp::now().to_string();
    let lines = [
        json!({ "type": "user", "cwd": review, "timestamp": now, "message": { "content": "look at their change here" } }),
        json!({ "type": "user", "cwd": one, "timestamp": now, "message": { "content": "and now over in my own worktree" } }),
    ];
    fs::write(
        project.join("theirs.jsonl"),
        lines.map(|l| l.to_string()).join("\n"),
    )
    .unwrap();
    let (code, out, err) = run(&repo, &home, &state, &["--sessions", "--json"]);
    assert_eq!(code, 0, "{err}");
    assert!(
        !rows(&out).iter().any(|r| r["id"] == "theirs"),
        "resuming it would start Claude in their worktree: {out}"
    );
    fs::remove_dir_all(&review).unwrap();
    let (_, out, _) = run(&repo, &home, &state, &["--sessions", "--json"]);
    assert!(!out.contains("theirs"), "nor once theirs is gone: {out}");
}

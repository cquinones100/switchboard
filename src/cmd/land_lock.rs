//! `land-lock`: the landing's commands that run inside a tab, for every way
//! a repository lands through a PR.
//!
//! ```text
//! land-lock phase [words]
//!                     shows the landing's step in this tab, the pane's
//!                     @agent_phase, its loop marked queue-and-clean's
//!                     (@agent_loop), since a session following the skill by
//!                     reading it never invokes it; no words clear it.
//!                     `tests failed [words]` and `review blocked [words]`
//!                     mark a failed stage, which the Landing view draws red
//!                     with the words after them
//! land-lock open-pr --title <title> --body-file <file>
//!                     the branch's first push and its PR, onto the branch
//!                     `wt --target` recorded, else the default branch
//!                     (src/cmd/land_open_pr.rs)
//! land-lock squash --message-file <f> [--onto <commit>] | --drop-backup
//!                     folds the branch's commits into one before the push,
//!                     with its checks, backup and review record
//!                     (src/cmd/land_squash.rs)
//! land-lock record clear | <tests|review|leak> <json> | found <json> | output <tests|review> <file>
//!                     keeps what this landing has done for the Landing
//!                     view's cells and detail, in landing.json in the
//!                     worktree's own git directory: a key's JSON object
//!                     (`tests` {ok, passed, failed, total, file}, `review`
//!                     {round, reviewer, clean_rounds, findings, summary},
//!                     `leak` {found}) in place of the last, stamped with
//!                     `at`; `found` adds an earlier round's finding
//!                     {round, title, fixed_by} to the list; `output` keeps
//!                     the file whole beside it (landing-output.log) and its
//!                     last 40 lines in the record; `clear` starts it again
//! land-lock queue-pr|dequeue-pr|pr-status <number>, move-pr <number> up|down|first, pr-queue
//!                     Switchboard's merge queue of PRs, for a repository
//!                     that lands through PRs with no merge queue of
//!                     GitHub's: a PR added at the back (exit 3 when it is
//!                     there already), taken out, where it is, moved, and
//!                     the whole queue (src/merge_queue), kept in the main
//!                     clone's git directory and run by the workspace's
//!                     server in trains
//! ```
//!
//! The phase is set on the caller's pane through the server.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Duration;

use serde_json::{Value, json};

use crate::mux::socket;
use crate::{util, worktree};

/// How long a queue mutex left by a killed process stands before it is
/// taken over, how long a change waits on it between tries, and how many
/// tries it makes.
const STALE_MUTEX_MS: u128 = 10_000;
const MUTEX_WAIT: Duration = Duration::from_millis(20);
const MUTEX_TRIES: u32 = 500;

const USAGE: &str = "usage: land-lock phase [words]|record ...|squash ...|open-pr --title <title> --body-file <file>|queue-pr|dequeue-pr|pr-status <number>|move-pr <number> up|down|first|pr-queue";

pub fn main(args: Vec<String>) -> ExitCode {
    let command = args.first().map(String::as_str).unwrap_or("");
    // The phase needs no repository, so it is set before the lookup below:
    // the landing clears it last, after its cleanup has removed the worktree.
    if command == "phase" {
        phase(&args[1..]);
        return ExitCode::SUCCESS;
    }
    if command == "record" {
        return record(&args[1..]);
    }
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let found = common_dir(&cwd).and_then(|common| {
        let here = worktree::git(&cwd, &["rev-parse", "--show-toplevel"]).ok()?;
        Some((common, here))
    });
    let Some((common, here)) = found else {
        eprintln!("not in a git repository");
        return ExitCode::from(2);
    };
    let here = PathBuf::from(here);
    // Switchboard's merge queue of PRs (src/merge_queue).
    #[cfg(feature = "merge-queue")]
    if matches!(
        command,
        "queue-pr" | "dequeue-pr" | "move-pr" | "pr-status" | "pr-queue"
    ) && let Some(code) = crate::merge_queue::command(command, &args[1..], &common, &here)
    {
        return ExitCode::from(code);
    }
    #[cfg(not(feature = "merge-queue"))]
    if matches!(
        command,
        "queue-pr" | "dequeue-pr" | "move-pr" | "pr-status" | "pr-queue"
    ) {
        eprintln!("land-lock {command}: this build leaves out Switchboard's merge queue");
        return ExitCode::from(1);
    }
    let target = recorded_target(&here);
    match command {
        "open-pr" => super::land_open_pr::main(&common, &here, target, &args[1..]),
        "squash" => {
            let target = || target.or_else(|| crate::tabs::git::default_branch(&common));
            super::land_squash::main(&args[1..], &cwd, target)
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

/// How many of the last output's lines the record keeps.
const OUTPUT_TAIL: usize = 40;

const RECORD_USAGE: &str = "usage: land-lock record clear | <tests|review|leak> <json> | found <json> | output <tests|review> <file>";

/// `land-lock record`, as the module's comment says.
fn record(args: &[String]) -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
    let Some(dir) = worktree::git(&cwd, &["rev-parse", "--show-toplevel"])
        .ok()
        .and_then(|top| crate::sources::landing::own_git_dir(Path::new(&top)))
    else {
        eprintln!("not in a git repository");
        return ExitCode::from(2);
    };
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match record_in(&dir, &words, util::now_ms()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(RecordError::Usage) => {
            eprintln!("{RECORD_USAGE}");
            ExitCode::from(2)
        }
        Err(RecordError::Io(e)) => {
            eprintln!("land-lock record: {e}");
            ExitCode::FAILURE
        }
    }
}

/// `land-lock record <words>` for the checkout at `top`: codex-review's
/// `--round` keeping the Landing view's record of its rounds. Its failing is
/// only said, never stopping the round.
pub fn record_at(top: &Path, words: &[&str]) {
    let Some(dir) = crate::sources::landing::own_git_dir(top) else {
        return;
    };
    match record_in(&dir, words, util::now_ms()) {
        Ok(()) => {}
        Err(RecordError::Usage) => eprintln!("land-lock record: {RECORD_USAGE}"),
        Err(RecordError::Io(e)) => eprintln!("land-lock record: {e}"),
    }
}

enum RecordError {
    Usage,
    Io(io::Error),
}

impl From<io::Error> for RecordError {
    fn from(e: io::Error) -> Self {
        RecordError::Io(e)
    }
}

/// Changes the record in the git directory `dir` as `words` say, at `now`
/// (ms), the rest of it kept.
fn record_in(dir: &Path, words: &[&str], now: i64) -> Result<(), RecordError> {
    use crate::sources::landing::{OUTPUT, RECORD};
    let file = dir.join(RECORD);
    let object = |text: &str| -> Result<Value, RecordError> {
        match serde_json::from_str::<Value>(text) {
            Ok(Value::Object(mut map)) => {
                map.insert("at".into(), now.into());
                Ok(Value::Object(map))
            }
            _ => Err(RecordError::Usage),
        }
    };
    let mut data = util::read_json_object(&file);
    match words {
        ["clear"] => {
            let _ = fs::remove_file(dir.join(OUTPUT));
            data.clear();
        }
        [key @ ("tests" | "review" | "leak"), text] => {
            data.insert(key.to_string(), object(text)?);
        }
        ["found", text] => {
            let found = object(text)?;
            match data.get_mut("found").and_then(Value::as_array_mut) {
                Some(list) => list.push(found),
                None => {
                    data.insert("found".into(), [found].into());
                }
            }
        }
        ["output", of @ ("tests" | "review"), path] => {
            let bytes = fs::read(path)?;
            util::write_atomic(dir.join(OUTPUT), &bytes)?;
            let text = String::from_utf8_lossy(&bytes);
            // Kept as text alone: no escape sequence of a log reaches the
            // record the Landing view draws.
            let lines: Vec<String> = text
                .lines()
                .map(|l| {
                    l.chars()
                        .filter(|c| *c == '\t' || !c.is_control())
                        .collect()
                })
                .collect();
            let tail = &lines[lines.len().saturating_sub(OUTPUT_TAIL)..];
            data.insert(
                "output".into(),
                json!({ "of": of, "tail": tail, "lines": lines.len(), "at": now }),
            );
        }
        _ => return Err(RecordError::Usage),
    }
    util::write_atomic(&file, util::json_compact(&Value::Object(data)))?;
    Ok(())
}

/// Shows the landing's step on the caller's pane, and marks its loop
/// queue-and-clean's; no words clear the step and leave the loop. Outside a
/// Switchboard pane it does nothing.
fn phase(words: &[String]) {
    if !socket::in_pane() {
        return;
    }
    let words = worktree::one_line(&words.join(" "));
    if words.is_empty() {
        let _ = socket::ask(&["set", "-u", "@agent_phase"]);
    } else {
        let _ = socket::ask(&["set", "@agent_phase", &words]);
        let _ = socket::ask(&["set", "@agent_loop", "queue"]);
    }
}

/// Runs `change` holding the mutex directory `lock`, the one routine every
/// landing queue is changed with (the merge queue's `pr.queue`,
/// src/merge_queue), so two changes made at once can't lose one; a mutex
/// left by a killed process for over ten seconds is taken over. `what`
/// names the queue when it stays locked.
pub(crate) fn under_mutex<T>(
    lock: &Path,
    what: &str,
    change: impl FnOnce() -> io::Result<T>,
) -> io::Result<T> {
    let mut tries = 0;
    while let Err(e) = fs::create_dir(lock) {
        if e.kind() != io::ErrorKind::AlreadyExists {
            return Err(e);
        }
        let stale = fs::metadata(lock)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age.as_millis() > STALE_MUTEX_MS);
        if stale {
            let _ = fs::remove_dir_all(lock);
        }
        tries += 1;
        if tries > MUTEX_TRIES {
            return Err(io::Error::other(format!("{what} stayed locked")));
        }
        std::thread::sleep(MUTEX_WAIT);
    }
    let result = change();
    let _ = fs::remove_dir_all(lock);
    result
}

/// The branch the worktree at `here` lands on, as `wt --target` recorded
/// it, `None` when it named none.
fn recorded_target(here: &Path) -> Option<String> {
    let branch = worktree::git(here, &["rev-parse", "--abbrev-ref", "HEAD"]).ok()?;
    worktree::git(
        here,
        &["config", "--get", &format!("branch.{branch}.wtnTarget")],
    )
    .ok()
    .filter(|t| !t.is_empty())
}

/// An entry for the worktree at `path`, made now, naming the Claude session
/// and the pane this runs in when it runs in one.
#[cfg(feature = "merge-queue")]
pub(crate) fn new_entry(path: &str) -> Value {
    let mut entry = json!({
        "path": path,
        "since": util::now_ms(),
    });
    for (key, variable) in [
        ("pane", "SWITCHBOARD_PANE"),
        ("session", "CLAUDE_CODE_SESSION_ID"),
    ] {
        if let Some(value) = std::env::var(variable).ok().filter(|v| !v.is_empty()) {
            entry[key] = Value::String(value);
        }
    }
    entry
}

/// The repository's shared git directory, from any of its worktrees, as an
/// absolute path with its links resolved. `--path-format=absolute` would say
/// it at once, but needs git 2.31, so the relative answer is resolved here.
pub fn common_dir(cwd: &Path) -> Option<PathBuf> {
    let common = worktree::git(cwd, &["rev-parse", "--git-common-dir"]).ok()?;
    cwd.join(common).canonicalize().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_record_merges_its_keys_and_keeps_the_output_s_tail() {
        let scratch = crate::tabs::git::tests::Scratch::new("land-record");
        let dir = &scratch.0;
        let read = || util::read_json(dir.join(crate::sources::landing::RECORD)).unwrap();
        let ok = |words: &[&str], now| assert!(record_in(dir, words, now).is_ok(), "{words:?}");
        ok(&["tests", r#"{"passed":412,"failed":0,"total":412}"#], 5);
        ok(&["review", r#"{"round":1,"reviewer":"codex"}"#], 6);
        ok(
            &["found", r#"{"round":1,"title":"a","fixed_by":"abc1234"}"#],
            7,
        );
        ok(&["found", r#"{"round":2,"title":"b"}"#], 8);
        let r = read();
        assert_eq!(r["tests"]["passed"], 412);
        assert_eq!(r["tests"]["at"], 5);
        assert_eq!(r["review"]["round"], 1, "another key kept");
        assert_eq!(r["found"].as_array().unwrap().len(), 2, "found adds");
        ok(
            &[
                "review",
                r#"{"round":2,"reviewer":"codex","clean_rounds":1}"#,
            ],
            9,
        );
        assert_eq!(read()["review"]["round"], 2, "a key replaced whole");

        let out = dir.join("out.txt");
        let text: String = (1..=50).map(|n| format!("line {n}\n")).collect();
        fs::write(&out, text).unwrap();
        ok(&["output", "tests", out.to_str().unwrap()], 10);
        let r = read();
        let tail = r["output"]["tail"].as_array().unwrap();
        assert_eq!((tail.len(), &tail[0]), (40, &json!("line 11")));
        assert_eq!(r["output"]["lines"], 50);
        assert!(dir.join(crate::sources::landing::OUTPUT).is_file());

        assert!(matches!(
            record_in(dir, &["tests", "not json"], 11),
            Err(RecordError::Usage)
        ));
        assert!(matches!(
            record_in(dir, &["other", "{}"], 11),
            Err(RecordError::Usage)
        ));
        ok(&["clear"], 12);
        assert_eq!(read(), json!({}));
        assert!(!dir.join(crate::sources::landing::OUTPUT).exists());
    }
}

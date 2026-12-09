//! A commit's story told ahead of time, so the diff opens on the story at
//! once rather than waiting on Haiku: the diff's part, ported from
//! tmux/diff-story-ahead.sh. The workspace hands the diff a tab's new
//! commit (the plugin API's `Event::Commit`, `switchboard diff --ahead`),
//! one branch at a time (`switchboard`'s src/diff/ahead.rs decides which).
//!
//! It compares with the same base the diff would (git.rs), tells the story
//! as the diff would (tell.rs), keeping it in the cache by the diff's own
//! text, and is done once it is told. A story told with a warning (its
//! answer mostly named hunks the diff doesn't have) is told, the warning
//! given back. The story's key told is kept per worktree, and a second run
//! with the same key, or while one runs, does nothing.
//!
//! Once told, the story's habits are looked for in the same process
//! (habits.rs), where the workspace checked whose code it is, and kept
//! beside it, so an open diff takes them up once they are saved. Before
//! the look, it lets go of the worktree's lock and says `told` on a line of its stdout (`told: <warning>`
//! with one), so the workspace can tell the next branch's story while
//! this one's habits are looked for.

use std::path::{Path, PathBuf};
use std::time::Duration;

use super::tell::{Asked, Heard, Teller};
use super::{git, habits, story};
use crate::{paths, util};

/// What the program says on stdout once the story is told and kept.
pub const TOLD: &str = "told";

/// How long the story is given, its own wait and a bit.
const GIVE_UP: Duration = Duration::from_secs(330);

// ── The program ─────────────────────────────────────────────────────────────

fn state_file(git_dir: &Path) -> PathBuf {
    paths::state_dir()
        .join("diff-story-ahead")
        .join(git_dir.to_string_lossy().replace('/', "%"))
}

/// The lock that keeps a worktree to one run at a time, taken away however
/// the run ends.
struct Lock(PathBuf);

impl Drop for Lock {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir(&self.0);
    }
}

/// Tells the story of the commit the branch in `dir` is at, once, with the
/// tab's plan note `plan` ("" for none) as its context: any warning it was
/// told with, or why it couldn't be told.
pub fn commit(dir: &Path, plan: &str) -> Result<Option<String>, String> {
    // Asked by `switchboard diff --ahead` itself, or by a server that
    // checked an older schema, the story off still sends nothing.
    if !crate::host::settings::is_on("diff_story") {
        return Ok(None);
    }
    let Ok(facts) = git::facts(dir) else {
        return Ok(None);
    };
    let state = state_file(&facts.git_dir);
    let lock = PathBuf::from(format!("{}.lock", state.display()));
    let _ = std::fs::create_dir_all(state.parent().unwrap_or(Path::new("/")));
    if std::fs::create_dir(&lock).is_err() {
        return Ok(None);
    }
    let _lock = Lock(lock);
    // A base that couldn't be fetched isn't the one M-d will compare with
    // once it can: left to try again rather than told against the old one.
    let base = match git::cached_base(&facts.top) {
        Some(b) => b,
        None => match git::fetch_base(&facts.top) {
            Some(found) if found.fetched => found.base,
            Some(found) => return Err(format!("Could not fetch {}", found.base)),
            None => return Err("Couldn't work out the PR's base branch".into()),
        },
    };
    let change = git::read_change(&facts.top, &base).map_err(|e| e.to_string())?;
    // The story told and the prompt's version it was told with, by the
    // story's own key, which holds the generated files: a new prompt, a
    // new commit or a change to which files are generated (an uncommitted
    // .gitattributes) tells it again.
    let key = format!("{} v{}", story::key_of(&change).0, story::version());
    if util::read_text(&state).is_some_and(|t| t.trim() == key) {
        return Ok(None);
    }
    let (warning, told) = tell_ahead(&change, plan)?;
    let _ = util::write_atomic(&state, format!("{key}\n"));
    // Told and kept: the worktree's lock let go of before the look, so a
    // commit made meanwhile is told by the next run, and the workspace
    // told so it can tell the next branch's story.
    drop(_lock);
    {
        use std::io::Write;
        let mut out = std::io::stdout().lock();
        let _ = match &warning {
            Some(w) => writeln!(out, "{TOLD}: {w}"),
            None => writeln!(out, "{TOLD}"),
        };
        let _ = out.flush();
    }
    // Its habits looked for once, unless kept or looked for elsewhere;
    // what comes of it is kept beside the story.
    if let Some(story) = told {
        let _ = habits::Looker::for_ahead().find(&habits::Asked::of(&story, &change), &|_| {});
    }
    Ok(warning)
}

/// Tells the story of the change against `base`, as M-d would, the tab's
/// plan note `plan` ("" for none) its context; gives any warning it was
/// told with and the story told, or why it couldn't be told.
pub fn tell_ahead(
    change: &git::Change,
    plan: &str,
) -> Result<(Option<String>, Option<story::Story>), String> {
    // Nothing to tell: told, as far as the next commit is concerned.
    if story::worth_telling(change).is_err() {
        return Ok((None, None));
    }
    // Its generated files left out, decided once, as M-d decides it.
    let (key, paths) = story::key_of(change);
    let (entries, diffs, hunks) = story::told_of(change);
    let commits = story::commits(&change.raw_commits);
    let lines = entries.iter().map(|e| e.additions + e.deletions).sum();
    let context = story::plan_context(Some(plan));
    let model = story::model(entries.len(), lines, !context.is_empty()).to_string();
    let asked = Asked {
        top: change.top.clone(),
        key,
        input: story::input(&entries, &diffs, &hunks, &commits, &context),
        paths,
        files: diffs,
        hunks,
        model,
        plan: !context.is_empty(),
        fresh: false,
        conflicted: change.unmerged || change.entries.iter().any(|e| e.status == 'U'),
        commit: change.right.clone(),
    };
    // A story kept is told even while a merge is unresolved; with none, the
    // teller sends nothing then and says so (tell::CONFLICT), tried again
    // later.
    let teller = Teller::default();
    let (tx, rx) = std::sync::mpsc::channel::<Heard>();
    {
        let teller = teller.clone();
        std::thread::spawn(move || {
            teller.tell(&asked, &|heard| {
                if !matches!(heard, Heard::Progress(_)) {
                    let _ = tx.send(heard);
                }
            });
        });
    }
    let heard = rx.recv_timeout(GIVE_UP);
    teller.stop();
    match heard {
        Ok(Heard::Told(story)) => Ok((story::missed_text(&story), Some(*story))),
        Ok(Heard::Untold(why)) => Err(why),
        Ok(Heard::Progress(_)) => Err("the story stopped".into()),
        Err(_) => Err(format!(
            "gave up waiting after {} seconds",
            GIVE_UP.as_secs()
        )),
    }
}

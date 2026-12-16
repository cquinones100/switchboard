//! `switchboard diff-story`: the story M-d tells of the pane's branch, as
//! Markdown, so the Claude in a tab can read the story you are looking at
//! (Switchboard's part of Claude's instructions names it). New with the port:
//! the tmux version kept its stories in Neovim, where no command reached them.
//!
//! It reads the same change M-d's story is told of (the branch's commits
//! against its PR's base, `git::read_change`), takes its key as M-d and the
//! story told ahead do (`story::key_of`) and prints the story kept under it
//! in the cache's `diff-story/`, as the diff menu's Copy the story as Markdown copies it
//! (`story::markdown`, under its title when the story was told, from its
//! `.model` file, and when this command read the change), placed against
//! that committed change
//! (`place::place`), and `--html` draws it as M-d's Story view: what isn't
//! committed yet is in neither, so nothing of it leaves the computer
//! through them. Both carry the story's habits as the diff kept them
//! beside it (the diff's habits.rs), each place checked against the
//! commit told, never the worktree, so no line they quote is uncommitted
//! (a habit's sentence and a reason to cut are the look's own words, from
//! the worktree as it read it), or say that the look is still
//! running, was skipped or failed. It only reads: the base is the one M-d kept for the
//! branch's commit (`git::cached_base`), never fetched or asked of GitHub,
//! and no story is ever asked of Claude, so with no base kept or no story
//! told it says so and exits 0. `--path` prints the story's file instead,
//! whether or not it is there yet.
//!
//! `--behavior-dir` is for the `behavior-diff` skill, which runs the change
//! on its merge base and on the branch: it prints the folder the runs go in
//! (the diff's runs.rs), made ready with a `change.json` naming the commits,
//! and says on stderr what is wrong with runs already there that can't be
//! read. It needs no story told yet, only M-d's base, found again
//! when none is kept for this commit, and refuses a worktree of
//! someone else's PR, whose code runs only in `switchboard try --sealed`,
//! one whose commits `trust::yours_or_listed` refuses, and any while M-d
//! tells no story, which the runs show in.
//!
//! The directory is the pane's as the workspace has it (`display cwd`, which
//! follows a tab's `@tab_dir`, as M-d does), else the current one.

use crate::settings::Key;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use crate::diff::{app, git, habits, place, runs, story, tell};
use crate::mux::socket;
use crate::{settings, util};

/// How wide --html draws the Story view: room for the outline and a
/// column wide enough for its changes side by side.
const PAGE_COLS: u16 = 170;

/// The diff's options as M-d runs with them, for --html.
fn page_options() -> app::Options {
    app::Options {
        story: true,
        easy: false,
        key_help: false,
        light: false,
        haiku: false,
        server: false,
        clipboard: false,
        alone: true,
        keep: false,
        pointer: false,
        side_by_side: settings::is_on(settings::Key::DIFF_SIDE_BY_SIDE),
    }
}

/// What is said when the change has no story kept.
pub const UNTOLD: &str = "No story told for this change yet: open M-d, which tells it.";
/// What is said while M-d tells no story (Settings' diff_story off).
pub const STORY_OFF: &str =
    "M-d tells no story while Settings' \"Diff told as a story\" (diff_story) is off.";

/// What is said of someone else's code asked to run.
const UNTRUSTED: &str = "this worktree is someone else's PR, checked out untrusted, so none of its code runs here: `switchboard try --sealed` runs it sealed off";

/// `switchboard diff-story [--path | --behavior-dir] [dir]`.
pub fn main(args: Vec<String>) -> ExitCode {
    let mut path_only = false;
    let mut behavior = false;
    let mut html = None;
    let mut dir = None;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--path" => path_only = true,
            "--behavior-dir" => behavior = true,
            "--html" => html = Some(PAGE_COLS),
            "--cols" => match args.next().and_then(|n| n.parse::<u16>().ok()) {
                Some(n) if n >= 80 => html = Some(n),
                _ => return usage(),
            },
            "-h" | "--help" => {
                println!(
                    "Usage: switchboard diff-story [--path | --html [--cols <n>] | --behavior-dir] [dir]\n\
                     Prints the story M-d tells of the branch's change, as Markdown; --path prints its file;\n\
                     --html prints M-d's Story view as one HTML page, <n> columns wide (170 unless said);\n\
                     both are of the committed change alone, with no edit not yet committed;\n\
                     --behavior-dir prints the folder /behavior-diff writes the change's runs into, made ready\n\
                     with a change.json of what they are of, and says what is wrong with runs already there."
                );
                return ExitCode::SUCCESS;
            }
            _ if arg.starts_with('-') => return usage(),
            _ if dir.is_none() => dir = Some(PathBuf::from(arg)),
            _ => return usage(),
        }
    }
    let dir = dir.unwrap_or_else(pane_dir);
    if behavior {
        return match behavior_dir(&dir) {
            Ok(folder) => {
                println!("{}", folder.display());
                ExitCode::SUCCESS
            }
            Err(why) => {
                eprintln!("switchboard diff-story: {why}");
                ExitCode::from(1)
            }
        };
    }
    if !path_only && !settings::is_on(Key::DIFF_STORY) {
        println!("{STORY_OFF}");
        return ExitCode::SUCCESS;
    }
    match read(&dir, html) {
        Err(why) => {
            eprintln!("switchboard diff-story: {why}");
            ExitCode::from(1)
        }
        Ok(Found::NoBase) if path_only => {
            eprintln!(
                "switchboard diff-story: no base kept for this commit, so no story file yet: open M-d"
            );
            ExitCode::from(1)
        }
        Ok(Found::NoBase) => {
            println!("{UNTOLD}");
            ExitCode::SUCCESS
        }
        Ok(Found::Change { file, .. }) if path_only => {
            println!("{}", file.display());
            ExitCode::SUCCESS
        }
        Ok(Found::Change { story, .. }) => {
            match story {
                Some(text) => print!("{text}"),
                None => println!("{UNTOLD}"),
            }
            ExitCode::SUCCESS
        }
    }
}

fn usage() -> ExitCode {
    eprintln!(
        "Usage: switchboard diff-story [--path | --html [--cols <n>] | --behavior-dir] [dir]"
    );
    ExitCode::from(2)
}

/// The pane's directory as the workspace has it, else the current one.
fn pane_dir() -> PathBuf {
    std::env::var_os("SWITCHBOARD_PANE")
        .and_then(|_| socket::ask_ok(&["display", "cwd"]).ok())
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| crate::paths::home()))
}

/// The folder for the runs of `dir`'s change, made ready.
fn behavior_dir(dir: &Path) -> Result<PathBuf, String> {
    if !settings::is_on(Key::DIFF_STORY) {
        return Err(STORY_OFF.into());
    }
    let facts = git::facts(dir).map_err(|_| "not in a git repository".to_string())?;
    if crate::trust::is_untrusted(&facts.top) {
        return Err(UNTRUSTED.into());
    }
    // Its commands run with your credentials, as `switchboard try`'s do.
    crate::trust::yours_or_listed(&crate::paths::home(), &facts.top)?;
    // Found as M-d finds it when the branch has a commit M-d hasn't read,
    // as when runs out of date are run again.
    let base = git::cached_base(dir)
        .or_else(|| git::fetch_base(dir).map(|b| b.base))
        .ok_or("no base found to run this change against")?;
    let change = git::read_to_work_tree(&facts.top, &base).map_err(|e| e.to_string())?;
    let told = change.told_part();
    let of = runs::Of {
        commit: told.right.clone(),
        base: told.left.clone(),
        uncommitted: change.holds_uncommitted(),
        base_worktree: base_worktree(&facts.top),
        prefix: crate::util::now_ms().to_string(),
    };
    let folder = runs::folder(&facts.top, git::branch_of(&facts.git_dir).as_deref());
    let (key, _) = story::key_of(told);
    let ready = runs::prepare(&folder, &key, &of).map_err(|e| e.to_string())?;
    let written = ready.join(runs::FILE);
    if let Ok(at) = std::fs::metadata(&written).and_then(|m| m.modified())
        && let Err(why) = runs::read(&written, at)
    {
        eprintln!(
            "switchboard diff-story: {} can't be read: {why}",
            runs::FILE
        );
    }
    Ok(ready)
}

/// Where the merge base of a repository's branches is checked out to run,
/// one worktree shared by its checkouts: named after the main clone, with a
/// hash of its path, since two clones may share a name.
fn base_worktree(top: &Path) -> PathBuf {
    let main = crate::tabs::git::main_clone(top);
    let name = main.file_name().unwrap_or_default().to_string_lossy();
    let hash: String = crate::tabs::color::sha256(main.to_string_lossy().as_bytes())
        .iter()
        .take(4)
        .map(|b| format!("{b:02x}"))
        .collect();
    crate::paths::cache_dir()
        .join("behavior-diff")
        .join(format!("{name}-{hash}"))
        .join("base")
}

/// What was found of `dir`'s change.
enum Found {
    /// M-d kept no base for the branch's commit, so no story can be kept.
    NoBase,
    /// The story's file, and the story as Markdown when one is kept.
    Change {
        file: PathBuf,
        story: Option<String>,
    },
}

fn read(dir: &Path, html: Option<u16>) -> Result<Found, String> {
    let facts = git::facts(dir).map_err(|_| "not in a git repository".to_string())?;
    let Some(base) = git::cached_base(dir) else {
        return Ok(Found::NoBase);
    };
    let change = &git::read_change(&facts.top, &base).map_err(|e| e.to_string())?;
    // This read's time and commit, which the Markdown says under its title
    // and the page in its case line, with the story's own.
    let read = git::Read::of(change);
    let (key, paths) = story::key_of(change);
    let file = tell::story_dir().join(format!("{key}.txt"));
    let (_, files, hunks) = story::told_of(change);
    let told = util::read_text(&file).and_then(|text| {
        let mut told = story::parse(&text, &paths, &files, &hunks).ok()?;
        story::check_example(&mut told, &files, &hunks);
        tell::kept_with(&file).onto(&mut told);
        told.habits = habits::shown(&told, change);
        Some(told)
    });
    // What the change does when it runs, as last run; one with edits not
    // committed is left out of both.
    let folder = runs::folder(&facts.top, git::branch_of(&facts.git_dir).as_deref());
    let ran = runs::read_at(&folder, &read.commit, &change.left).and_then(Result::ok);
    let text = match html {
        // The Story view as a page, drawn by the diff's own code.
        Some(cols) => told.and_then(|told| {
            let title = told.case.title.clone();
            app::story_page(
                page_options(),
                cols,
                change.clone(),
                told,
                ran.as_ref(),
                &title,
            )
        }),
        None => told.map(|told| {
            story::markdown(
                &place::place(&told, change),
                &read,
                ran.as_ref().map(|r| (r, read.commit.as_str())),
            )
        }),
    };
    Ok(Found::Change { file, story: text })
}

//! Whose code the standalone diff looks in for habits: `switchboard-diff`,
//! and `switchboard diff` run outside the workspace, which has no
//! trusted-dirs of its own to go by and never reads or writes Switchboard's
//! (`~/.config/switchboard/trusted-dirs`, which `src/trust.rs` keeps for the
//! workspace). So it asks before a look, and keeps the repositories
//! answered "Always" in a file of its own, `trusted` in its state folder
//! (`~/.local/state/switchboard-diff/trusted`), one real path a line, each a
//! repository's main clone, which its worktrees share (`repository`).
//!
//! Neither is asked when the branch has a commit beyond the default branch
//! that someone else wrote or committed. Where Switchboard answers for the
//! diff (`switchboard diff` outside the workspace), its own check decides
//! that (`src/trust.rs`, asked through the host); `switchboard-diff`, which
//! nothing answers, decides it with `branch_yours`, Switchboard's
//! `trust::branch_yours_or_listed` mirrored here since the diff never
//! depends on `switchboard`. A repository answered "Always" isn't looked in
//! then either, since that answer was given of your own code.

use std::path::{Path, PathBuf};

use switchboard_plugin_api::sdk;

use crate::util;

/// The file of repositories answered "Always": the standalone diff's own
/// state folder, whichever binary runs it, so `switchboard diff` outside
/// the workspace and `switchboard-diff` share it.
pub fn file() -> PathBuf {
    crate::host::folders_alone().state.join("trusted")
}

/// The repository a worktree at `top` belongs to, by its real path, as the
/// file keeps it: the main clone, whose `.git` every worktree of it shares,
/// so "Always" holds for each of its branches' worktrees; a repository
/// git can't name, `top` itself.
pub fn repository(top: &Path) -> Option<PathBuf> {
    let common = sdk::git(top, &["rev-parse", "--git-common-dir"])
        .ok()
        .and_then(|dir| std::fs::canonicalize(top.join(dir)).ok());
    match common {
        Some(dir) if dir.file_name().is_some_and(|n| n == ".git") => {
            dir.parent().map(Path::to_path_buf)
        }
        Some(dir) => Some(dir),
        None => std::fs::canonicalize(top).ok(),
    }
}

/// Whether the repository of the worktree at `top` was answered "Always".
pub fn listed(top: &Path) -> bool {
    let Some(want) = repository(top) else {
        return false;
    };
    util::read_text(file()).is_some_and(|text| {
        text.lines()
            .map(str::trim)
            .any(|l| !l.is_empty() && Path::new(l) == want)
    })
}

/// Keeps the repository of the worktree at `top` as answered "Always",
/// once.
pub fn keep(top: &Path) -> Result<(), String> {
    let want = repository(top).ok_or_else(|| format!("couldn't find {}", util::tilde(top)))?;
    // One answer kept at a time, by any program that keeps them (the two
    // binaries, a diff in each terminal), under a lock on a file beside
    // the list, so two never drop each other's line.
    let file = file();
    let lock = file.with_extension("lock");
    if let Some(dir) = lock.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let held = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&lock)
        .and_then(|f| f.lock().map(|()| f))
        .map_err(|e| format!("couldn't lock {}: {e}", util::tilde(&lock)))?;
    if listed(top) {
        return Ok(());
    }
    let mut text = util::read_text(&file).unwrap_or_default();
    if !text.is_empty() && !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&format!("{}\n", want.display()));
    let kept = util::write_atomic(&file, text)
        .map_err(|e| format!("couldn't keep {}: {e}", util::tilde(&file)));
    drop(held);
    kept
}

/// What git leaves in its folder while it brings in other commits, whose
/// files HEAD's commits don't account for.
const MIDWAY: &[&str] = &[
    "MERGE_HEAD",
    "SQUASH_MSG",
    "CHERRY_PICK_HEAD",
    "REVERT_HEAD",
    "rebase-merge",
    "rebase-apply",
];

/// The committer GitHub names on what it commits for you on the web,
/// whoever pressed the button.
const GITHUB_WEB: &str = "noreply@github.com";

/// What the habits' state says when Switchboard's check says no for a
/// reason the diff's mirror doesn't find.
pub const REFUSED: &str = "Switchboard doesn't trust this worktree";

/// What the habits' state says of someone else's pull request.
pub const UNTRUSTED: &str = "the worktree holds someone else's pull request";

/// What the habits' state says when the branch isn't all yours.
pub const OTHERS: &str = "the branch has someone else's commits";

/// Whether the branch checked out at `top` is all yours: every commit it
/// has beyond the default branch (origin's, or the first remote's; the
/// local main or master only with no remote) written and committed under
/// your git email, and git not partway through bringing in other commits.
/// Why not, else.
pub fn branch_yours(top: &Path) -> Result<(), String> {
    let git = |args: &[&str]| sdk::git(top, args).ok();
    // Someone else's pull request checked out by `wtpr`, in Switchboard's
    // review folder or marked so in its worktree's config, whatever email
    // its commits carry, as `trust::is_untrusted` has it.
    let review = sdk::home_join(".cache/switchboard/pr-review");
    let in_review = |p: &Path| {
        p.starts_with(&review) || std::fs::canonicalize(&review).is_ok_and(|r| p.starts_with(r))
    };
    let real = std::fs::canonicalize(top).unwrap_or_else(|_| top.to_path_buf());
    let marked = git(&["config", "--type=bool", "--get", "switchboard.untrusted"])
        .is_some_and(|v| v == "true");
    if in_review(top) || in_review(&real) || marked {
        return Err(UNTRUSTED.into());
    }
    let midway = MIDWAY.iter().any(|op| {
        git(&["rev-parse", "--git-path", op]).is_some_and(|path| top.join(path).exists())
    });
    if midway {
        return Err("git is partway through bringing in other commits".into());
    }
    let email = |var: &str| {
        git(&["var", var]).and_then(|ident| {
            let (_, rest) = ident.split_once('<')?;
            Some(rest.split_once('>')?.0.to_string())
        })
    };
    let me: Vec<String> = ["GIT_AUTHOR_IDENT", "GIT_COMMITTER_IDENT"]
        .iter()
        .filter_map(|v| email(v))
        .chain(git(&["config", "user.email"]))
        .filter(|e| !e.is_empty())
        .collect();
    let remotes = git(&["remote"]).unwrap_or_default();
    let remote = remotes
        .lines()
        .find(|r| *r == "origin")
        .or_else(|| remotes.lines().next())
        .map(str::to_string);
    let candidates: Vec<String> = match &remote {
        Some(r) => ["HEAD", "main", "master"]
            .map(|b| format!("refs/remotes/{r}/{b}"))
            .to_vec(),
        None => ["refs/heads/main", "refs/heads/master"]
            .map(str::to_string)
            .to_vec(),
    };
    let base = candidates
        .into_iter()
        .find(|r| git(&["rev-parse", "--verify", "--quiet", r]).is_some());
    if base.is_none() && remote.is_some() {
        return Err("the remote's default branch isn't here, so whose commits the branch holds can't be told".into());
    }
    let mut args = vec![
        "log",
        "--no-show-signature",
        "--format=%ae %ce",
        "HEAD",
        "--not",
    ];
    args.extend(base.as_deref());
    args.push("--");
    let emails = git(&args).ok_or("git couldn't list the branch's commits")?;
    let mine = |e: &str| me.iter().any(|m| m == e);
    let others = emails
        .lines()
        .filter_map(|l| l.split_once(' '))
        .any(|(author, committer)| {
            let ok = |e: &str| mine(e) || (e == GITHUB_WEB && mine(author));
            !ok(author) || !ok(committer)
        });
    if others {
        return Err(OTHERS.into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A repository on main with one commit, its email yours.
    fn repository(name: &str) -> PathBuf {
        let top = std::env::temp_dir().join(format!("diff-trusted-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&top);
        std::fs::create_dir_all(&top).unwrap();
        run(&top, &["init", "-q", "-b", "main"]);
        run(&top, &["config", "user.name", "Me"]);
        run(&top, &["config", "user.email", "me@example.com"]);
        run(&top, &["commit", "-q", "--allow-empty", "-m", "first"]);
        run(&top, &["checkout", "-q", "-b", "work"]);
        top
    }

    fn run(top: &Path, args: &[&str]) {
        let ok = sdk::git_command(top)
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "core.hooksPath=/dev/null",
            ])
            .args(args)
            .env_remove("GIT_AUTHOR_EMAIL")
            .env_remove("GIT_COMMITTER_EMAIL")
            .output()
            .unwrap()
            .status
            .success();
        assert!(ok, "git {args:?}");
    }

    #[test]
    fn a_branch_of_your_own_commits_is_yours_and_one_with_anothers_is_not() {
        let top = repository("branch");
        run(&top, &["commit", "-q", "--allow-empty", "-m", "mine"]);
        assert_eq!(branch_yours(&top), Ok(()));

        run(
            &top,
            &[
                "-c",
                "user.email=alex@example.com",
                "commit",
                "-q",
                "--allow-empty",
                "-m",
                "theirs",
            ],
        );
        assert_eq!(branch_yours(&top), Err(OTHERS.to_string()));

        // A worktree marked as someone else's pull request, whatever its
        // commits say.
        let mine = repository("marked");
        run(&mine, &["config", "switchboard.untrusted", "true"]);
        assert_eq!(branch_yours(&mine), Err(UNTRUSTED.to_string()));
        let _ = std::fs::remove_dir_all(&top);
        let _ = std::fs::remove_dir_all(&mine);
    }

    #[test]
    fn a_repository_answered_always_is_kept_once_by_its_real_path() {
        let top = repository("kept");
        assert!(!listed(&top));
        keep(&top).unwrap();
        keep(&top).unwrap();
        assert!(listed(&top));
        let real = std::fs::canonicalize(&top).unwrap();
        let lines = util::read_text(file()).unwrap();
        assert_eq!(
            lines.lines().filter(|l| Path::new(l) == real).count(),
            1,
            "{lines}"
        );
        // A worktree of it is, its repository being the same.
        let tree = top.with_file_name(format!(
            "{}-tree",
            top.file_name().unwrap().to_string_lossy()
        ));
        let _ = std::fs::remove_dir_all(&tree);
        run(
            &top,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "other",
                &tree.to_string_lossy(),
            ],
        );
        assert!(listed(&tree));
        // Another repository isn't.
        let other = repository("kept-other");
        assert!(!listed(&other));
        let _ = std::fs::remove_dir_all(&top);
        let _ = std::fs::remove_dir_all(&tree);
        let _ = std::fs::remove_dir_all(&other);
    }
}

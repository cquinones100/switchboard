//! The offer a tab's close question makes to remove the worktree it was
//! in, when that worktree's commits haven't landed (no PR, or work
//! abandoned), which the sweep would never remove and which holds its
//! build output until someone removes it by hand (boards 222 and 223).
//!
//! It is offered only for a tab whose panes are all in one worktree under
//! the main clone's `.claude/worktrees`, on a branch (not a detached
//! `HEAD`), not someone else's PR, and that no other tab is in, whose
//! `HEAD` neither `committed_on` nor a merged PR (`merged`) counts landed,
//! and whose changes can all be listed: no file marked assume-unchanged or
//! skip-worktree, no initialized submodule. What removing it would lose is
//! read before asking: the uncommitted and untracked files, each counted
//! by file, the files git ignores that are the worktree's own (not tool
//! output, a cache directory, a link or a copy of the main clone's file,
//! as the sweep tells them apart, a file inside a directory that is one
//! counted as that directory's), and the commits on no remote-tracking
//! branch as last fetched, which the kept branch still holds.
//!
//! Before removing, what the question was built from is read again
//! (`unchanged`): each path that would be lost, its index and working-tree
//! state and its size and time, the worktree's `HEAD`, and whether a pane
//! or a pane's program has it open; anything different, or unreadable,
//! keeps the worktree. Removal is `git worktree remove`, with `--force`
//! only when the question said something would be lost, and the branch
//! stays.
//!
//! Plain data and git here; `src/ui/close_offer.rs` puts it on the server.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::SystemTime;

use super::{UNDER, disposable, git_safe, listed, merged, real, upstream_of};
use crate::util;

/// What a tab's panes have open, and what the other tabs' panes have open.
#[derive(Clone, Debug, Default)]
pub struct Ask {
    pub dirs: Vec<PathBuf>,
    pub others: Vec<PathBuf>,
    /// Whether what GitHub answered of merged PRs counts (Settings' GitHub).
    pub github: bool,
}

/// One path that removing the worktree would lose, as read before asking.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Kept {
    /// `git status --porcelain` names it this way (its state and path).
    line: String,
    /// Its size and time, when it is there.
    stat: Option<(u64, Option<SystemTime>)>,
}

/// What the close question offers to remove, and what that would lose.
#[derive(Clone, Debug)]
pub struct Offer {
    pub main: PathBuf,
    pub tree: PathBuf,
    head: String,
    pub uncommitted: usize,
    pub untracked: usize,
    pub ignored: usize,
    /// Commits on no remote-tracking branch, as last fetched.
    pub unpushed: usize,
    /// Whether GitHub couldn't say whether its `HEAD` is a merged PR's
    /// head (not asked yet, the ask failed, or GitHub is off); never for a
    /// branch with no upstream on a GitHub origin, which has no PR to ask
    /// about.
    pub github_unknown: bool,
    kept: Vec<Kept>,
}

impl Offer {
    /// Whether removing it loses anything, so `--force` is needed.
    pub fn loses(&self) -> bool {
        self.uncommitted + self.untracked + self.ignored > 0
    }

    /// The worktree's name, its folder's.
    pub fn name(&self) -> String {
        self.tree
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The lines under the question: what removing it would lose, what its
    /// branch keeps, and whether GitHub could be checked.
    pub fn lines(&self) -> Vec<(String, String)> {
        let count = |n: usize, what: &str| {
            (n > 0).then(|| format!("{n} {what}{}", if n == 1 { "" } else { "s" }))
        };
        let lost: Vec<String> = [
            count(self.uncommitted, "uncommitted file"),
            count(self.untracked, "untracked file"),
            count(self.ignored, "ignored file"),
        ]
        .into_iter()
        .flatten()
        .collect();
        let mut lines = vec![("Worktree: ".to_string(), crate::paths::tilde(&self.tree))];
        if lost.is_empty() {
            lines.push((String::new(), "Nothing would be lost".to_string()));
        } else {
            lines.push(("Removing it loses ".to_string(), lost.join(", ")));
        }
        if self.unpushed > 0 {
            let n = self.unpushed;
            lines.push((
                "Its branch keeps ".to_string(),
                format!(
                    "{n} commit{} on no remote (as last fetched)",
                    if n == 1 { "" } else { "s" }
                ),
            ));
        }
        if self.github_unknown {
            lines.push((
                String::new(),
                "GitHub couldn't be checked for a merged PR".to_string(),
            ));
        }
        lines
    }
}

/// The worktree under `.claude/worktrees` that every one of `dirs` is in,
/// with its main clone; none when they are in no one worktree.
fn one_worktree(dirs: &[PathBuf]) -> Option<(PathBuf, PathBuf)> {
    let mut found: Option<(PathBuf, PathBuf)> = None;
    for dir in dirs {
        let main = super::main_clone_of(dir)?;
        let under = real(&main.join(UNDER));
        let first = real(dir)
            .strip_prefix(&under)
            .ok()?
            .components()
            .next()?
            .as_os_str()
            .to_owned();
        let tree = under.join(first);
        match &found {
            Some((_, t)) if *t != tree => return None,
            _ => found = Some((main, tree)),
        }
    }
    found
}

/// Whether a submodule of the worktree is initialized: its changes are in
/// a repository of its own, which no count here sees.
fn has_submodule(tree: &Path) -> bool {
    git_safe(tree, &["submodule", "status"])
        .ok()
        .is_none_or(|out| {
            out.lines()
                .any(|l| !l.trim().is_empty() && !l.starts_with('-'))
        })
}

/// The paths removing `tree` would lose, read now: the uncommitted, the
/// untracked and the ignored files of its own, in that order of kind.
fn losses(main: &Path, tree: &Path) -> Option<(Vec<Kept>, usize, usize, usize)> {
    // As git printed it: a trimmed first line would lose the space that
    // starts an unstaged change's status, and the path's first letter.
    let status = util::run_command(
        crate::worktree::git_command(tree)
            .args(crate::worktree::GIT_SAFE)
            .args([
                "-c",
                "core.quotePath=false",
                "status",
                "--porcelain",
                "--untracked-files=all",
                "--ignored=matching",
            ]),
    )
    .ok()?;
    let (mut uncommitted, mut untracked, mut ignored) = (0, 0, 0);
    let mut kept = Vec::new();
    for line in status.lines().filter(|l| l.len() > 3) {
        let rel = line[3..].trim_matches('"').to_string();
        // A repository of its own inside, which git lists as one folder: its
        // files and commits can't be counted here, so nothing is offered.
        let is_a_repository = rel.ends_with('/') && tree.join(&rel).join(".git").exists();
        if is_a_repository {
            return None;
        }
        let stat_of = |p: &Path| {
            std::fs::symlink_metadata(p)
                .ok()
                .map(|m| (m.len(), m.modified().ok()))
        };
        if let Some(rel) = line.strip_prefix("!! ") {
            let rel = rel.trim_matches('"');
            // Inside tool output or a cache counts as that directory's.
            let within_disposable = Path::new(rel.trim_end_matches('/'))
                .ancestors()
                .filter(|a| !a.as_os_str().is_empty())
                .any(|a| disposable(main, tree, &a.to_string_lossy()));
            if within_disposable {
                continue;
            }
            let here = tree.join(rel.trim_end_matches('/'));
            if rel.ends_with('/') {
                for file in files_under(main, tree, &here)? {
                    ignored += 1;
                    let inner = file.strip_prefix(tree).unwrap_or(&file).to_path_buf();
                    kept.push(Kept {
                        line: format!("!! {}", inner.display()),
                        stat: stat_of(&file),
                    });
                }
            } else {
                ignored += 1;
                kept.push(Kept {
                    line: line.to_string(),
                    stat: stat_of(&here),
                });
            }
            continue;
        }
        if line.starts_with("?? ") {
            untracked += 1;
        } else {
            uncommitted += 1;
        }
        // A rename names `old -> new`: the new path's state is what counts.
        let path = rel.rsplit(" -> ").next().unwrap_or(&rel);
        kept.push(Kept {
            line: line.to_string(),
            stat: stat_of(&tree.join(path)),
        });
    }
    Some((kept, uncommitted, untracked, ignored))
}

/// Every file under `dir`, links not followed, but what the sweep takes
/// as tool output or a cache (`disposable`), whose files are its own;
/// none when a repository of its own is anywhere inside, whose commits
/// can't be counted as files.
fn files_under(main: &Path, tree: &Path, dir: &Path) -> Option<Vec<PathBuf>> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let rel = p.strip_prefix(tree).unwrap_or(&p).to_string_lossy();
            if disposable(main, tree, &rel) {
                continue;
            }
            if e.file_name() == ".git" {
                return None;
            }
            if e.file_type().is_ok_and(|t| t.is_dir()) {
                stack.push(p);
            } else {
                out.push(p);
            }
        }
    }
    out.sort();
    Some(out)
}

fn head_of(tree: &Path) -> Option<String> {
    git_safe(tree, &["rev-parse", "HEAD"])
        .ok()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
}

/// What the close question offers for a tab, read off the server's task:
/// none when its panes aren't all in one worktree that qualifies, as the
/// module's opening says.
pub fn read(ask: &Ask) -> Option<Offer> {
    let (main, tree) = one_worktree(&ask.dirs)?;
    if super::is_open(&tree, &ask.others) || crate::trust::is_untrusted(&tree) {
        return None;
    }
    let entry = listed(&main).into_iter().find(|w| real(&w.path) == tree)?;
    let branch = entry.branch?;
    if super::hides_changes(&tree) || has_submodule(&tree) {
        return None;
    }
    let default = crate::tabs::git::default_branch(&main.join(".git"))?;
    let upstream = upstream_of(&default);
    let answer = ask
        .github
        .then(|| merged::answer(&main, &tree, &branch))
        .flatten();
    let head = head_of(&tree)?;
    let merged_head = (answer == Some(true)).then(|| head.clone());
    if super::commits_landed(&tree, &upstream, merged_head.as_deref()) {
        return None;
    }
    let (kept, uncommitted, untracked, ignored) = losses(&main, &tree)?;
    let unpushed = git_safe(
        &tree,
        &["rev-list", "--count", "HEAD", "--not", "--remotes"],
    )
    .ok()?
    .trim()
    .parse()
    .ok()?;
    let github_unknown = answer.is_none() && merged::askable(&main, &branch);
    Some(Offer {
        main,
        tree,
        head,
        uncommitted,
        untracked,
        ignored,
        unpushed,
        github_unknown,
        kept,
    })
}

/// Why the worktree can't go as the question said, read again now: a path
/// that would be lost changed, `HEAD` moved, a pane or a pane's program
/// (`open`) has it open, or any of that couldn't be read.
pub fn changed(offer: &Offer, open: &[PathBuf]) -> Option<String> {
    if super::is_open(&offer.tree, open) {
        return Some("a pane has it open".to_string());
    }
    let Some(head) = head_of(&offer.tree) else {
        return Some("its HEAD couldn't be read".to_string());
    };
    if head != offer.head {
        return Some("its HEAD moved".to_string());
    }
    match losses(&offer.main, &offer.tree) {
        Some((kept, ..)) if kept == offer.kept => None,
        Some(_) => Some("its files changed since you were asked".to_string()),
        None => Some("its files couldn't be read".to_string()),
    }
}

/// The worktree removed, its branch kept: `--force` only when the question
/// said something would be lost. What git said when it refused.
pub fn remove(offer: &Offer) -> Result<(), String> {
    let mut cmd = Command::new("git");
    cmd.arg("-C").arg(&offer.main).args(["worktree", "remove"]);
    if offer.loses() {
        cmd.arg("--force");
    }
    cmd.arg(&offer.tree);
    let out = util::output_of(&mut cmd).map_err(|e| format!("{e:#}"))?;
    if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@e")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@e")
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {out:?}");
        String::from_utf8_lossy(&out.stdout).into_owned()
    }

    /// A main clone of a bare origin with main pushed, and a worktree on a
    /// branch with a commit main lacks.
    fn setup() -> (crate::mux::socket::testing::TempDir, PathBuf, PathBuf) {
        let dir = crate::mux::socket::testing::TempDir::new();
        let origin = dir.path().join("origin.git");
        let main = dir.path().join("repo");
        run(
            dir.path(),
            &[
                "init",
                "-q",
                "--bare",
                "-b",
                "main",
                origin.to_str().unwrap(),
            ],
        );
        run(
            dir.path(),
            &[
                "clone",
                "-q",
                origin.to_str().unwrap(),
                main.to_str().unwrap(),
            ],
        );
        run(&main, &["checkout", "-q", "-b", "main"]);
        std::fs::write(main.join(".gitignore"), "target/\n*.local\n").unwrap();
        run(&main, &["add", ".gitignore"]);
        run(&main, &["commit", "-q", "-m", "start"]);
        run(&main, &["push", "-q", "origin", "main"]);
        run(&main, &["fetch", "-q", "origin"]);
        let main = main.canonicalize().unwrap();
        let tree = main.join(UNDER).join("work");
        run(
            &main,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "work",
                tree.to_str().unwrap(),
            ],
        );
        std::fs::write(tree.join("a.txt"), "a\n").unwrap();
        run(&tree, &["add", "a.txt"]);
        run(&tree, &["commit", "-q", "-m", "a"]);
        (dir, main, tree)
    }

    fn ask(dirs: &[PathBuf], others: &[PathBuf]) -> Ask {
        Ask {
            dirs: dirs.to_vec(),
            others: others.to_vec(),
            github: false,
        }
    }

    #[test]
    fn an_unlanded_worktree_is_offered_with_what_removing_it_loses() {
        let (_dir, _main, tree) = setup();
        std::fs::write(tree.join("a.txt"), "changed\n").unwrap();
        std::fs::create_dir_all(tree.join("notes")).unwrap();
        std::fs::write(tree.join("notes/one.md"), "1").unwrap();
        std::fs::write(tree.join("notes/two.md"), "2").unwrap();
        std::fs::write(tree.join("data.local"), "rows").unwrap();
        // A build's output goes with it, counted for nothing.
        std::fs::create_dir_all(tree.join("target/debug")).unwrap();
        std::fs::write(
            tree.join("target/CACHEDIR.TAG"),
            "Signature: 8a477f597d28d172789f06886806bc55",
        )
        .unwrap();
        std::fs::write(tree.join("target/debug/app"), "bin").unwrap();
        // A cache inside an ignored folder of its own is that cache's.
        std::fs::create_dir_all(tree.join("env.local/lib/__pycache__")).unwrap();
        std::fs::write(tree.join("env.local/lib/__pycache__/m.pyc"), "c").unwrap();
        std::fs::write(tree.join("env.local/lib/m.py"), "m").unwrap();
        let offer = read(&ask(&[tree.join("notes")], &[])).unwrap();
        assert_eq!(
            (
                offer.uncommitted,
                offer.untracked,
                offer.ignored,
                offer.unpushed
            ),
            (1, 2, 2, 1)
        );
        assert!(offer.loses());
        // Never pushed: there is no PR for GitHub to be asked about.
        assert!(!offer.github_unknown);
        let words: Vec<String> = offer.lines().into_iter().map(|(l, t)| l + &t).collect();
        assert!(words.contains(
            &"Removing it loses 1 uncommitted file, 2 untracked files, 2 ignored files".to_string()
        ));
        assert!(
            words.contains(&"Its branch keeps 1 commit on no remote (as last fetched)".to_string())
        );
        assert_eq!(changed(&offer, &[]), None);
        std::fs::write(tree.join("notes/one.md"), "edited").unwrap();
        assert!(changed(&offer, &[]).is_some());
    }

    #[test]
    fn an_unstaged_edit_made_again_after_the_offer_keeps_the_worktree() {
        let (_dir, _main, tree) = setup();
        std::fs::write(tree.join("a.txt"), "edited\n").unwrap();
        let offer = read(&ask(std::slice::from_ref(&tree), &[])).unwrap();
        assert_eq!(offer.uncommitted, 1);
        assert_eq!(changed(&offer, &[]), None);
        std::fs::write(tree.join("a.txt"), "edited again, longer\n").unwrap();
        assert!(changed(&offer, &[]).is_some());
    }

    #[test]
    fn a_repository_cloned_inside_is_never_offered() {
        let (_dir, _main, tree) = setup();
        std::fs::create_dir_all(tree.join("nested")).unwrap();
        run(&tree.join("nested"), &["init", "-q"]);
        assert!(read(&ask(std::slice::from_ref(&tree), &[])).is_none());
    }

    #[test]
    fn a_repository_cloned_inside_an_ignored_folder_is_never_offered() {
        let (_dir, _main, tree) = setup();
        std::fs::create_dir_all(tree.join("deps.local/lib")).unwrap();
        run(&tree.join("deps.local/lib"), &["init", "-q"]);
        assert!(read(&ask(std::slice::from_ref(&tree), &[])).is_none());
    }

    #[test]
    fn an_ignored_folder_with_an_accented_name_counts_its_files() {
        let (_dir, _main, tree) = setup();
        std::fs::create_dir_all(tree.join("données.local")).unwrap();
        std::fs::write(tree.join("données.local/a.csv"), "a").unwrap();
        std::fs::write(tree.join("données.local/b.csv"), "b").unwrap();
        let offer = read(&ask(std::slice::from_ref(&tree), &[])).unwrap();
        assert_eq!(offer.ignored, 2);
        assert!(offer.loses());
    }

    #[test]
    fn a_pushed_branch_nobody_asked_github_about_says_so() {
        let (_dir, main, tree) = setup();
        run(&tree, &["push", "-q", "-u", "origin", "work"]);
        run(
            &main,
            &["remote", "set-url", "origin", "git@github.com:o/r.git"],
        );
        let offer = read(&ask(std::slice::from_ref(&tree), &[])).unwrap();
        assert!(offer.github_unknown);
        assert!(
            offer
                .lines()
                .iter()
                .any(|(_, t)| t == "GitHub couldn't be checked for a merged PR")
        );
    }

    #[test]
    fn no_offer_for_the_main_clone_a_landed_or_shared_worktree_or_a_detached_head() {
        let (_dir, main, tree) = setup();
        assert!(read(&ask(std::slice::from_ref(&main), &[])).is_none());
        assert!(read(&ask(&[tree.clone(), main.clone()], &[])).is_none());
        assert!(read(&ask(std::slice::from_ref(&tree), &[tree.join("sub")])).is_none());
        run(&tree, &["checkout", "-q", "--detach"]);
        assert!(read(&ask(std::slice::from_ref(&tree), &[])).is_none());
        run(&tree, &["checkout", "-q", "work"]);
        run(&tree, &["push", "-q", "origin", "HEAD:main"]);
        run(&main, &["fetch", "-q", "origin"]);
        assert!(read(&ask(std::slice::from_ref(&tree), &[])).is_none());
    }

    #[test]
    fn removal_keeps_the_branch_and_forces_only_for_a_loss() {
        let (_dir, main, tree) = setup();
        std::fs::write(tree.join("new.txt"), "n").unwrap();
        let offer = read(&ask(std::slice::from_ref(&tree), &[])).unwrap();
        assert!(offer.loses());
        remove(&offer).unwrap();
        assert!(!tree.exists());
        assert!(run(&main, &["branch", "--list", "work"]).contains("work"));
    }
}

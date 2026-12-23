//! A landed worktree removed as its tab's Claude restarts in the main clone,
//! and `switchboard leave-worktree <cleared> <pids> <command>...`, which
//! does it.
//!
//! A Claude that removes the worktree it works in has its next command
//! refused by Claude Code, which moves it to an empty `~/.claude-empty-*`
//! folder it never takes away. So `switchboard item-done`, run by a Claude
//! in a pane from the worktree it works in, leaves the worktree there once
//! it has shown that nothing in it would be lost, and has the server keep
//! what it cleared on that pane (`CLEARED`, a mark no command typed in a pane
//! may set). `switchboard respawn`'s `claude --resume` in that pane checks
//! it again (`Cleared::check`, src/mux/respawn.rs), refusing while anything
//! has changed, then starts this program in Claude's place, which waits for
//! that Claude to end, removes the worktree and its branch, and becomes
//! the command that resumes the conversation. It becomes it whatever
//! happens to the worktree, saying in the workspace, and in Notifications,
//! what was left.
//!
//! It runs in the pane rather than in the server, so a server restarting on
//! a new build meanwhile leaves nothing half done.

use std::io::IsTerminal;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::mux::socket;
use crate::worktree_sweep::parse;
use crate::{util, worktree};

/// The pane option holding the worktree `item-done` cleared there, as JSON.
pub const CLEARED: &str = "@cleared_worktree";

/// How long the Claude hung up is given to end before its worktree is kept.
const ENDING: Duration = Duration::from_secs(20);

/// A worktree nothing would be lost by removing, as `item-done` found it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cleared {
    pub tree: PathBuf,
    pub main: PathBuf,
    pub branch: String,
    /// The commit shown to have landed.
    pub head: String,
}

impl Cleared {
    /// Why removing it now would lose something: a file changed, or its
    /// branch or commit no longer the one cleared. A worktree already gone
    /// leaves its branch to check, and a branch already gone nothing.
    pub fn check(&self) -> Result<(), String> {
        if self.branch_at().is_some_and(|at| at != self.head) {
            return Err(format!("{} has commits made since", self.branch));
        }
        if !self.tree.exists() {
            return Ok(());
        }
        let git = |args: &[&str]| {
            worktree::git(&self.tree, args).map_err(|e| format!("git {}: {}", args[0], first(&e)))
        };
        let changes = git(&["status", "--porcelain"])?;
        if !changes.is_empty() {
            return Err(format!(
                "uncommitted changes: {}",
                changes.replace('\n', ", ")
            ));
        }
        if git(&["branch", "--show-current"])? != self.branch {
            return Err(format!("it is no longer on {}", self.branch));
        }
        Ok(())
    }

    /// Removes the worktree from the main clone, never by force, and its
    /// branch (`-D`, since a squash leaves it looking unmerged); what was
    /// left, when anything was. The branch goes too when git let go of the
    /// worktree but couldn't delete all of its files (something still
    /// writing there), and stays with one git refused to remove.
    pub fn remove(&self) -> Result<(), String> {
        let name = self.name();
        let mut left = Vec::new();
        if self.tree.exists() || self.is_gits() {
            let tree = self.tree.to_string_lossy();
            if let Err(e) = worktree::git(&self.main, &["worktree", "remove", &tree]) {
                let why = format!("git worktree remove: {}", first(&e));
                if self.is_gits() {
                    return Err(format!("Kept the worktree {name}: {why}"));
                }
                left.push(format!(
                    "Removed the worktree {name}, but not all its files: {why}"
                ));
            }
        }
        if self.branch_at().is_some()
            && let Err(e) = worktree::git(&self.main, &["branch", "-D", &self.branch])
        {
            left.push(format!(
                "Kept the branch {}: git branch -D: {}",
                self.branch,
                first(&e)
            ));
        }
        if left.is_empty() {
            Ok(())
        } else {
            Err(left.join("; "))
        }
    }

    /// Whether git still has the worktree, as far as it can say.
    fn is_gits(&self) -> bool {
        worktree::git(&self.main, &["worktree", "list", "--porcelain"]).map_or(true, |list| {
            parse(&list).iter().any(|w| w.path == self.tree)
        })
    }

    /// The commit its branch is at, if the branch is there.
    fn branch_at(&self) -> Option<String> {
        let name = format!("refs/heads/{}", self.branch);
        worktree::git(&self.main, &["rev-parse", "--verify", "--quiet", &name]).ok()
    }

    /// The worktree's folder name, as a message names it.
    pub fn name(&self) -> String {
        self.tree
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    /// The command that removes it once `pids` have ended, then becomes
    /// `command`.
    pub fn then(&self, exe: &Path, pids: &[u32], command: Vec<String>) -> Vec<String> {
        let pids: Vec<String> = pids.iter().map(u32::to_string).collect();
        let mut words = vec![
            exe.to_string_lossy().into_owned(),
            "leave-worktree".into(),
            serde_json::to_string(self).unwrap_or_default(),
            pids.join(","),
        ];
        words.extend(command);
        words
    }
}

/// Git's own message, its first line.
fn first(e: &anyhow::Error) -> String {
    format!("{e:#}")
        .lines()
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Removes it once its Claude has ended; what was left, when anything was.
fn leave(cleared: &Cleared, pids: &[u32], wait: Duration) -> Result<(), String> {
    let kept = |why: String| format!("Kept the worktree {}: {why}", cleared.name());
    if !util::ended(pids, wait) {
        return Err(kept("its Claude hadn't ended".into()));
    }
    cleared.check().map_err(kept)?;
    cleared.remove()
}

/// Sets what a hangup and Ctrl-C do to this process and the git it runs.
fn on_hangup_and_interrupt(handler: libc::sighandler_t) {
    // SAFETY: SIG_IGN and SIG_DFL run no code of this process.
    unsafe {
        libc::signal(libc::SIGHUP, handler);
        libc::signal(libc::SIGINT, handler);
    }
}

/// Whether this pane was closed meanwhile, its hangup ignored: the server,
/// which keeps the terminal open for as long as anything uses it, no longer
/// has the pane, or is gone and its terminal with it.
fn pane_closed() -> bool {
    let gone = std::env::var("SWITCHBOARD_PANE").is_ok_and(|pane| {
        socket::ask(&["show", "-t", &pane, CLEARED]).is_ok_and(|(code, ..)| code != 0)
    });
    gone || !std::io::stdin().is_terminal()
}

/// `switchboard leave-worktree`.
pub fn main(args: Vec<String>) -> ExitCode {
    let [cleared, pids, program, rest @ ..] = args.as_slice() else {
        eprintln!("leave-worktree is run by switchboard respawn, never by hand");
        return ExitCode::from(2);
    };
    let Ok(cleared) = serde_json::from_str::<Cleared>(cleared) else {
        eprintln!("leave-worktree: not a worktree item-done cleared: {cleared}");
        return ExitCode::from(2);
    };
    let pids: Vec<u32> = pids.split(',').filter_map(|p| p.parse().ok()).collect();
    println!("Removing the worktree {}…", cleared.name());
    // The pane closed, or Ctrl-C, mustn't leave the worktree half removed.
    on_hangup_and_interrupt(libc::SIG_IGN);
    if let Err(left) = leave(&cleared, &pids, ENDING) {
        eprintln!("{left}");
        // Said now to whoever is there, and kept in Notifications, since the
        // conversation has already said it was cleaned up.
        let _ = socket::ask(&["say", &left]);
        let _ = socket::ask(&["notice", &left]);
    }
    on_hangup_and_interrupt(libc::SIG_DFL);
    if pane_closed() {
        return ExitCode::SUCCESS;
    }
    let failed = Command::new(program).args(rest).exec();
    eprintln!("leave-worktree: couldn't start {program}: {failed}");
    ExitCode::from(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::socket::testing::TempDir;
    use crate::worktree::git_scratch;

    fn cleared() -> (TempDir, Cleared) {
        let dir = TempDir::new();
        let main = dir.path().canonicalize().unwrap().join("main");
        std::fs::create_dir_all(&main).unwrap();
        git_scratch(&main, &["init", "-q", "-b", "main"]);
        git_scratch(&main, &["commit", "-q", "--allow-empty", "-m", "one"]);
        let tree = main.join(".claude/worktrees/work");
        git_scratch(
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
        let head = git_scratch(&tree, &["rev-parse", "HEAD"]);
        let cleared = Cleared {
            tree,
            main,
            branch: "work".into(),
            head,
        };
        (dir, cleared)
    }

    #[test]
    fn a_worktree_as_it_was_cleared_goes_with_its_branch() {
        let (_dir, c) = cleared();
        assert_eq!(c.check(), Ok(()));
        assert_eq!(leave(&c, &[], Duration::ZERO), Ok(()));
        assert!(!c.tree.exists());
        assert!(!worktree::branch_exists(&c.main, "work"));
    }

    #[test]
    fn anything_changed_since_keeps_it() {
        let (_dir, c) = cleared();
        std::fs::write(c.tree.join("new.txt"), "new\n").unwrap();
        let left = leave(&c, &[], Duration::ZERO).unwrap_err();
        assert!(left.contains("Kept the worktree work"), "{left}");
        assert!(left.contains("new.txt"), "{left}");
        git_scratch(&c.tree, &["add", "new.txt"]);
        git_scratch(&c.tree, &["commit", "-q", "-m", "two"]);
        assert!(c.check().unwrap_err().contains("commits made since"));
        git_scratch(&c.tree, &["checkout", "-q", "-b", "other", "main"]);
        git_scratch(&c.main, &["branch", "-f", "work", &c.head]);
        assert!(c.check().unwrap_err().contains("no longer on work"));
        assert!(c.tree.exists());
    }

    #[test]
    fn a_worktree_already_gone_still_has_its_branch_checked() {
        let (_dir, c) = cleared();
        git_scratch(&c.main, &["worktree", "remove", c.tree.to_str().unwrap()]);
        assert_eq!(c.check(), Ok(()));
        git_scratch(&c.main, &["checkout", "-q", "work"]);
        git_scratch(&c.main, &["commit", "-q", "--allow-empty", "-m", "two"]);
        git_scratch(&c.main, &["checkout", "-q", "main"]);
        assert!(leave(&c, &[], Duration::ZERO).is_err());
        assert!(worktree::branch_exists(&c.main, "work"));
        git_scratch(&c.main, &["branch", "-D", "work"]);
        assert_eq!(leave(&c, &[], Duration::ZERO), Ok(()));
    }

    #[test]
    fn a_worktree_folder_deleted_by_hand_goes_from_git_with_its_branch() {
        let (_dir, c) = cleared();
        std::fs::remove_dir_all(&c.tree).unwrap();
        assert_eq!(leave(&c, &[], Duration::ZERO), Ok(()));
        assert!(!c.is_gits());
        assert!(!worktree::branch_exists(&c.main, "work"));
    }

    #[test]
    fn a_removal_git_only_half_does_takes_the_branch_and_says_files_were_left() {
        use std::os::unix::fs::PermissionsExt;
        let (_dir, mut c) = cleared();
        let held = c.tree.join("held");
        std::fs::create_dir(&held).unwrap();
        std::fs::write(held.join("file"), "x\n").unwrap();
        git_scratch(&c.tree, &["add", "held"]);
        git_scratch(&c.tree, &["commit", "-q", "-m", "held"]);
        c.head = git_scratch(&c.tree, &["rev-parse", "HEAD"]);
        let mode =
            |bits| std::fs::set_permissions(&held, std::fs::Permissions::from_mode(bits)).unwrap();
        mode(0o555);
        let left = leave(&c, &[], Duration::ZERO).unwrap_err();
        mode(0o755);
        assert!(left.contains("but not all its files"), "{left}");
        assert!(c.tree.exists());
        assert!(!worktree::branch_exists(&c.main, "work"));
    }

    #[test]
    fn a_claude_still_running_keeps_it() {
        let (_dir, c) = cleared();
        let left = leave(&c, &[std::process::id()], Duration::ZERO).unwrap_err();
        assert!(left.contains("hadn't ended"), "{left}");
        assert!(c.tree.exists());
    }
}

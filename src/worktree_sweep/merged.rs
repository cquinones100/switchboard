//! A worktree's branch merged as a PR on GitHub, the proof of landing a
//! squash merge needs once the default branch has changed its lines since,
//! when merging the branch no longer leaves the default branch's tree as
//! it is (`committed_on`). Only a PR in the main clone's `origin`
//! repository counts, merged into that repository's default branch as
//! GitHub names it, whose head is the worktree's `HEAD`: a commit made on
//! the branch after the merge is in no PR, so a moved `HEAD` proves
//! nothing.
//!
//! Only a branch whose upstream is on origin is asked about, by that
//! upstream's name (`branch.<name>.merge`), never the local one, so no name
//! that was never pushed goes to GitHub. The hourly sweep asks, off the
//! server's task, after its fetch (`look`); the answers are kept here, per
//! repository, branch and `HEAD`, holding only for the default branch they
//! were asked for, so the sweep run by a tab's close, and `still_landed`
//! before a removal, read them (`proven`) without waiting on GitHub. A
//! merged answer is kept until the default branch changes; one that found
//! none is asked again by the next look, since the PR may merge meanwhile.

use std::collections::HashMap;
use std::path::Path;
use std::sync::{LazyLock, Mutex};

use super::{Listed, UNDER, real};
use crate::integrations::github::{self, Repo};
use crate::worktree::git_safe;

/// What GitHub answered for one repository: the default branch asked for,
/// and whether each branch at each `HEAD` was a merged PR's head.
#[derive(Default)]
struct Known {
    base: String,
    heads: HashMap<(String, String), bool>,
}

static KNOWN: LazyLock<Mutex<HashMap<Repo, Known>>> = LazyLock::new(Mutex::default);

/// The repository origin names, read from `remote.origin.url` as
/// configured (as `land-lock open-pr` reads it), never rewritten by an
/// `insteadOf`.
fn origin_repo(main: &Path) -> Option<Repo> {
    let url = git_safe(main, &["config", "--get", "remote.origin.url"]).ok()?;
    github::parse_remote(url.trim())
}

/// The name of `branch`'s upstream on origin, when it has one there.
fn upstream_name(main: &Path, branch: &str) -> Option<String> {
    let remote = git_safe(
        main,
        &["config", "--get", &format!("branch.{branch}.remote")],
    )
    .ok()?;
    if remote.trim() != "origin" {
        return None;
    }
    let merge = git_safe(
        main,
        &["config", "--get", &format!("branch.{branch}.merge")],
    )
    .ok()?;
    merge
        .trim()
        .strip_prefix("refs/heads/")
        .filter(|n| !n.is_empty())
        .map(str::to_string)
}

fn head_of(tree: &Path) -> Option<String> {
    git_safe(tree, &["rev-parse", "HEAD"])
        .ok()
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
}

/// Whether GitHub can be asked about `branch`: origin is a repository on
/// GitHub and the branch's upstream is on it. A branch never pushed has no
/// PR to ask about.
pub fn askable(main: &Path, branch: &str) -> bool {
    origin_repo(main).is_some() && upstream_name(main, branch).is_some()
}

/// What is known of a worktree's `HEAD` on branch `branch`: `Some(true)`
/// when GitHub named a merged PR into the default branch with it as head,
/// `Some(false)` when it named none, `None` when nobody has asked (or the
/// branch has no upstream on origin, or origin isn't on GitHub).
pub fn answer(main: &Path, tree: &Path, branch: &str) -> Option<bool> {
    let repo = origin_repo(main)?;
    let name = upstream_name(main, branch)?;
    let head = head_of(tree)?;
    let known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    known.get(&repo)?.heads.get(&(name, head)).copied()
}

/// The `HEAD` GitHub proved merged, when the worktree's current `HEAD` is
/// one: what `super::landed` compares with the `HEAD` it reads.
pub fn proven(main: &Path, tree: &Path, branch: &str) -> Option<String> {
    (answer(main, tree, branch) == Some(true))
        .then(|| head_of(tree))
        .flatten()
}

/// GitHub asked about every worktree of `main` under `UNDER` whose branch
/// has an upstream on origin, open or not and however recently used, but
/// for one whose `HEAD` is already known merged into the current default
/// branch. Runs off the server's task; a failed ask makes the answer
/// unknown, an earlier one that found no merged PR dropped (one that found
/// it stays: a merged PR stays merged).
pub fn look(main: &Path, listed: &[Listed]) {
    let Some(repo) = origin_repo(main) else {
        return;
    };
    let under = real(&main.join(UNDER));
    let mut asks: Vec<(String, String)> = listed
        .iter()
        .filter(|w| !w.locked && w.path.is_dir())
        .filter_map(|w| {
            let path = real(&w.path);
            if !path.starts_with(&under) || path == under || crate::trust::is_untrusted(&path) {
                return None;
            }
            let name = upstream_name(main, w.branch.as_deref()?)?;
            Some((name, head_of(&path)?))
        })
        .collect();
    asks.sort();
    asks.dedup();
    if asks.is_empty() {
        return;
    }
    let Ok(base) = crate::autopilot::issues::wait_for(github::default_branch(&repo, "sweep"))
    else {
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(entry) = known.get_mut(&repo) {
            entry.heads.retain(|_, merged| *merged);
        }
        return;
    };
    {
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        let entry = known.entry(repo.clone()).or_default();
        if entry.base != base {
            *entry = Known {
                base: base.clone(),
                heads: HashMap::new(),
            };
        }
        asks.retain(|k| entry.heads.get(k) != Some(&true));
    }
    for (name, head) in asks {
        let asked = crate::autopilot::issues::wait_for(github::merged_pr_with_head(
            &repo,
            &repo.owner,
            &name,
            &head,
            Some(&base),
            "sweep",
        ));
        let Ok(merged) = asked else {
            let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(entry) = known.get_mut(&repo) {
                entry.heads.remove(&(name, head));
            }
            continue;
        };
        let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
        let entry = known.entry(repo.clone()).or_default();
        if entry.base == base {
            entry.heads.insert((name, head), merged);
        }
    }
}

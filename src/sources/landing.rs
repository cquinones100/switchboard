//! What is landing in each repository a tab is in, for mission control's
//! Landing view: Switchboard's merge queue, read from the files
//! `land-lock queue-pr` keeps in the main clone's git directory
//! (src/merge_queue), and GitHub's merge queue, as `queues` last heard it,
//! joined to it on the server. Found from files alone, with no git process:
//! a worktree's `.git` file names its git directory, whose `commondir`
//! leads to the shared one, whose config names origin and whose
//! `refs/remotes/origin/HEAD` the default branch.
//!
//! Mission control's Landing view (`view_items`), in place of the Merge
//! queues view, is there only while something lands, a section per
//! repository and way, each titled by the way it lands by (board 193):
//! "<repo> · lands by GitHub's merge queue" with every PR in it, and
//! "<repo> · lands by Switchboard's merge queue" with its trains and the
//! PRs waiting; then the tabs whose PR merged while queue-and-clean lands
//! it, until their worktree is gone.
//!
//! A queued PR is filed under the tab whose pane queued it (its `pane`),
//! else the tab whose Claude runs its `session`, so tabs sharing a
//! directory don't all show it. Only an entry from before entries named
//! them goes by its worktree, and only when one tab is in it.
//!
//! The server runs this off its task on every tick, since it reads a few
//! files per repository.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};

use serde_json::Value;

use crate::items::{Item, State, Target};
use crate::mux::{PaneId, TabId};
use crate::repos::Way;
use crate::util;

/// A repository a tab is in, and what lands there.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RepoLanding {
    /// Its shared git directory, which Switchboard's merge queue is in.
    pub common: PathBuf,
    /// `owner/name` on GitHub, from origin.
    pub repo: Option<String>,
    /// What the view calls it: `owner/name`, else its folder's name.
    pub name: String,
    /// The default branch, as `origin/HEAD` names it.
    pub branch: Option<String>,
    /// How it lands, as repos.json sets it (`repos::lands_by_key`),
    /// `None` while it isn't set.
    pub method: Option<crate::repos::Way>,
    /// Switchboard's merge queue of PRs onto the default branch
    /// (src/merge_queue).
    pub prs: crate::merge_queue::Queue,
    /// The workflow of its full tests, while they are watched
    /// (`repos::watched_tests_of`).
    pub full_tests: Option<String>,
    /// The tab each of its PRs was queued from (`tab_of`).
    pub pr_tabs: HashMap<u64, TabId>,
    /// What each of its queued PRs' landings recorded of itself, by
    /// number (`read_record` of its worktree).
    pub pr_records: HashMap<u64, Value>,
}

/// What one read found: each repository the tabs are in, in the order
/// their tabs first come.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Read {
    pub repos: Vec<RepoLanding>,
    /// The shared git directory of each tab in a linked worktree, which
    /// the Landing view keeps a merged PR's row by until it is cleaned up.
    pub linked: HashMap<TabId, PathBuf>,
}

/// A directory's worktree (`root`) and its repository's common git
/// directory, with links resolved, or `None` outside a git repository.
pub fn git_of(dir: &Path) -> Option<(PathBuf, PathBuf)> {
    for at in dir.ancestors() {
        let dot_git = at.join(".git");
        let Ok(meta) = fs::metadata(&dot_git) else {
            continue;
        };
        let root = at.canonicalize().ok()?;
        if meta.is_dir() {
            return Some((root, dot_git.canonicalize().ok()?));
        }
        let text = fs::read_to_string(&dot_git).ok()?;
        let named = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
        let gitdir = at.join(named);
        // A submodule or a --separate-git-dir clone has no commondir: its
        // git directory is the shared one.
        let common = match fs::read_to_string(gitdir.join("commondir")) {
            Ok(text) => gitdir.join(text.trim()),
            Err(_) => gitdir,
        };
        return Some((root, common.canonicalize().ok()?));
    }
    None
}

/// A worktree's own git directory (a linked worktree's under the shared
/// one's `worktrees/`, the main clone's `.git`), from its `.git` alone.
pub fn own_git_dir(root: &Path) -> Option<PathBuf> {
    let dot_git = root.join(".git");
    let meta = fs::metadata(&dot_git).ok()?;
    if meta.is_dir() {
        return Some(dot_git);
    }
    let text = fs::read_to_string(&dot_git).ok()?;
    let named = text.lines().find_map(|l| l.strip_prefix("gitdir:"))?.trim();
    Some(root.join(named))
}

/// What a landing has done so far (`land-lock record`): its tests' counts,
/// its review's rounds, its leak check (`{"skipped": true}` as it is read,
/// outside Switchboard's clone, where none runs) and the tail of its last output,
/// kept in the worktree's own git directory, where nothing commits it and
/// it goes when the worktree does.
pub const RECORD: &str = "landing.json";
/// The whole of that last output, kept beside the record.
pub const OUTPUT: &str = "landing-output.log";

/// The record of the landing in the worktree at `root`, when it has one.
pub fn read_record(root: &Path) -> Option<Value> {
    util::read_json(own_git_dir(root)?.join(RECORD)).filter(Value::is_object)
}

// A repository's landing, read from its shared git directory.
fn repo_landing(root: &Path, common: &Path) -> RepoLanding {
    let repo = super::repo::origin_of(root).map(|r| r.to_string());
    let folder = if common.file_name().is_some_and(|n| n == ".git") {
        common.parent().unwrap_or(common)
    } else {
        common
    };
    let branch = fs::read_to_string(common.join("refs/remotes/origin/HEAD"))
        .ok()
        .and_then(|t| {
            t.trim()
                .strip_prefix("ref: refs/remotes/origin/")
                .map(str::to_string)
        });
    let key = repo
        .clone()
        .unwrap_or_else(|| common.to_string_lossy().into_owned());
    let set = crate::repos::entry_of(&crate::repos::read_safely(), &key);
    let method = crate::repos::lands_of(&set);
    let full_tests = crate::repos::watched_tests_of(&set);
    let prs = crate::merge_queue::read(common);
    let pr_records = prs
        .prs
        .iter()
        .filter_map(|q| Some((q.number, read_record(Path::new(&q.path))?)))
        .collect();
    RepoLanding {
        common: common.to_path_buf(),
        name: repo.clone().unwrap_or_else(|| {
            folder
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default()
        }),
        repo,
        branch,
        method,
        prs,
        full_tests,
        pr_tabs: HashMap::new(),
        pr_records,
    }
}

/// A tab as the landing read sees it: where it works (`TabInfo.dirs`), its
/// panes, and the Claude sessions running in them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabPlace {
    pub id: TabId,
    pub dirs: Vec<PathBuf>,
    pub panes: Vec<PaneId>,
    pub sessions: Vec<String>,
}

// The tab a queued PR belongs to: the one holding its pane, else the one
// whose Claude runs its session, else, for an entry from before entries
// named them, the one tab whose worktree is the entry's (none when several
// tabs share it, since any of them may have queued it).
fn tab_of(
    q: &crate::merge_queue::Queued,
    tabs: &[TabPlace],
    roots: &HashMap<TabId, PathBuf>,
) -> Option<TabId> {
    if let Some(pane) = q.pane.as_deref().and_then(|p| p.parse::<PaneId>().ok())
        && let Some(t) = tabs.iter().find(|t| t.panes.contains(&pane))
    {
        return Some(t.id);
    }
    if let Some(session) = q.session.as_deref()
        && let Some(t) = tabs
            .iter()
            .find(|t| t.sessions.iter().any(|s| s == session))
    {
        return Some(t.id);
    }
    if q.pane.is_some() || q.session.is_some() {
        return None;
    }
    let path = PathBuf::from(&q.path);
    let mut there = tabs.iter().filter(|t| roots.get(&t.id) == Some(&path));
    let one = there.next()?;
    there.next().is_none().then_some(one.id)
}

/// Each repository the tabs are in (by the first of a tab's directories in
/// a git repository) with what lands there, each queued PR filed under the
/// tab that queued it (`tab_of`). Each repository's files are read once.
/// The one at `pilot`, autopilot's, is among them with no tab in it too
/// while its full tests are watched, since their failure holds autopilot.
pub fn landing_of(tabs: &[TabPlace], pilot: Option<&Path>) -> Read {
    let mut repos: Vec<RepoLanding> = Vec::new();
    let mut roots = HashMap::new();
    let mut linked = HashMap::new();
    for tab in tabs {
        let Some((root, common)) = tab.dirs.iter().find_map(|d| git_of(d)) else {
            continue;
        };
        if common.parent() != Some(root.as_path()) {
            linked.insert(tab.id, common.clone());
        }
        if !repos.iter().any(|r| r.common == common) {
            repos.push(repo_landing(&root, &common));
        }
        roots.insert(tab.id, root);
    }
    if let Some((root, common)) = pilot.and_then(git_of)
        && !repos.iter().any(|r| r.common == common)
    {
        // Not watched any more, what was known of them is still to clear.
        let watched = |r: &RepoLanding| r.full_tests.is_some() || !r.prs.full.is_empty();
        repos.extend(Some(repo_landing(&root, &common)).filter(watched));
    }
    for r in &mut repos {
        r.pr_tabs = r
            .prs
            .prs
            .iter()
            .filter_map(|q| Some((q.number, tab_of(q, tabs, &roots)?)))
            .collect();
    }
    Read { repos, linked }
}

/// A worktree's folder name, what the view calls a landing no tab has.
fn folder_of(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// A train's name as the views say it: `ci/train-3` is train 3, and a
/// train named by its tip's hash (`ci/train-1a2b3c4d5e6f`, as the queue
/// names them) goes by its first four characters, train 1a2b, so a card
/// keeps room for its CI time and its tab.
pub fn train_name(branch: &str) -> String {
    let id = branch.strip_prefix("ci/train-").unwrap_or(branch);
    format!("train {}", id.get(..4).unwrap_or(id))
}

/// A tab as the Landing view names it: its id, its place among the tabs,
/// its name, and whether it waits on you.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ViewTab {
    pub id: TabId,
    pub index: usize,
    pub name: String,
    pub waiting: bool,
    /// Its PR's number once GitHub says it merged, while its linked
    /// worktree is still there, with that worktree's shared git directory:
    /// the Landing view keeps its row, landed, until it is cleaned up.
    pub landed: Option<(u64, PathBuf)>,
    /// When it merged (ms), where the PR board has it.
    pub merged_at: Option<i64>,
    /// Its Claude is at work.
    pub working: bool,
}

/// A section's heading (board 193): the repository's name as its title,
/// the way it lands by and when a tab there is done as its words, its
/// count, and what UX 2.0 draws at its right edge in place of the count,
/// whose part that isn't a count `note` is.
/// `way` names the section's columns. Its title says the way too
/// ("repo · lands by GitHub's merge queue"), for the list a narrow screen
/// shows and the phone's groups, which draw the title alone.
fn header(
    id: &str,
    name: &str,
    way: Way,
    onto: &str,
    count: usize,
    right: &str,
    note: &str,
) -> Item {
    let title = format!("{name} · {}", way.lands_words());
    Item::new(format!("header:{id}"), title).data(serde_json::json!({
        "header": true,
        "count": count,
        "right": right,
        "way": way.key(),
        "name": name,
        "words": way_words(way, onto),
        "note": note,
    }))
}

/// A section's words: how it lands and when a tab there is done, onto
/// `branch`.
fn way_words(way: Way, branch: &str) -> String {
    format!("{}  ·  {}", way.lands_words(), way.done_words(branch))
}

/// The Landing view's rows: for each repository with something landing, a
/// section for its merge queue, `queued` giving
/// a repository's merge queue rows (`queues::queue_items`) by its
/// `owner/name`. Two clones of one repository show its merge queue once,
/// with the first. A repository whose default branch's full tests failed
/// has its section too, and, while the view is in front (`keep`), one whose
/// full tests are watched, to say when they last passed.
pub fn view_items(
    repos: &[RepoLanding],
    queued: &dyn Fn(&str) -> Vec<Item>,
    tabs: &[ViewTab],
    keep: bool,
) -> Vec<Item> {
    let mut items = Vec::new();
    let mut shown: Vec<String> = Vec::new();
    for r in repos {
        let default = r.branch.as_deref().unwrap_or("the default branch");
        let queue = match &r.repo {
            Some(repo) if !shown.iter().any(|s| s.eq_ignore_ascii_case(repo)) => {
                shown.push(repo.clone());
                queued(repo)
            }
            _ => Vec::new(),
        };
        if !queue.is_empty() {
            // GitHub's merge queue's entries, under GitHub's merge queue
            // whatever way the repository is set to by now.
            items.push(header(
                &format!("{}:queue", r.common.display()),
                &r.name,
                Way::GithubQueue,
                default,
                queue.len(),
                &format!("{} in GitHub's queue", queue.len()),
                "",
            ));
        }
        let github_queue = !queue.is_empty();
        items.extend(queue);
        let ours = r.prs.busy()
            || r.prs.held.is_some()
            || r.prs.full.broken.is_some()
            || (keep && r.full_tests.is_some());
        if ours {
            items.extend(our_queue_items(r, tabs));
        }
        // The tabs whose PR merged, kept, landed, until their worktree is
        // cleaned up: under the section of the way the repository lands
        // by, which is drawn for them when nothing else lands that way.
        let landed: Vec<&ViewTab> = tabs
            .iter()
            .filter(|t| t.landed.as_ref().is_some_and(|(_, c)| *c == r.common))
            .collect();
        if let Some(way) = r.method
            && !landed.is_empty()
        {
            let shown = match way {
                Way::GithubQueue => github_queue,
                Way::SwitchboardQueue => ours,
                _ => false,
            };
            if !shown {
                items.push(header(
                    &format!("{}:landed", r.common.display()),
                    &r.name,
                    way,
                    default,
                    landed.len(),
                    &format!("{} landed", landed.len()),
                    "",
                ));
            }
            for t in landed {
                let number = t.landed.as_ref().map_or(0, |(n, _)| *n);
                // Kept while queue-and-clean is its tab's loop
                // (`ViewTab.landed`): cleaning up while its Claude works,
                // else stopped with the worktree left (an approval it
                // waits for, or a cleanup that failed).
                let cleaning = t.working;
                let mut merged = r.prs.merged.iter();
                let merged = merged.find(|m| m.number == number).map(|m| m.at);
                let step = if cleaning {
                    "merged · cleaning up"
                } else {
                    "merged · its worktree is still there"
                };
                let mut item =
                    Item::new(format!("landed:{}", t.id), format!("#{number} {}", t.name))
                        .detail(format!("{step} · tab {}", t.index))
                        .state(if t.waiting {
                            State::Attention
                        } else {
                            State::Idle
                        })
                        .target(Target::Tab(t.id))
                        .data(serde_json::json!({
                            "landed": {
                                "way": way.key(), "cleaning": cleaning, "tab": t.id.to_string(),
                                "repo": r.repo, "number": number,
                            },
                            "search": format!("{} #{number}", r.name),
                        }));
                item.time = merged.or(t.merged_at);
                items.push(item);
            }
        }
    }
    items
}

/// What a section's heading says of the default branch's full tests:
/// failed, or how long ago they passed, with what passed only on its
/// second try; empty while they aren't known.
fn full_words(full: &crate::merge_queue::full::Full) -> String {
    use crate::merge_queue::full::named;
    use crate::ui::when::{Said, ago};
    if full.broken.is_some() {
        return " · full tests failed".into();
    }
    if let Some(again) = &full.again {
        return format!(" · full tests: running {} again", named(&again.names));
    }
    let Some(passed) = &full.passed else {
        return String::new();
    };
    let at = ago(Some(passed.at / 1000), util::now_secs(), Said::Ago);
    match passed.flaky.as_slice() {
        [] => format!(" · full tests passed {at}"),
        flaky => format!(
            " · full tests passed {at}, {} on the second try",
            named(flaky)
        ),
    }
}

/// The row of a default branch whose full tests failed: what failed, and
/// what is being done about it.
fn broken_item(r: &RepoLanding, broken: &crate::merge_queue::full::Broken) -> Item {
    let branch = r.branch.as_deref().unwrap_or("the default branch");
    let fixes: Vec<String> = broken.fixes.iter().map(|n| format!("#{n}")).collect();
    let fix = match (broken.issue, fixes.as_slice()) {
        (None, _) => "its issue isn't filed yet".to_string(),
        (Some(issue), []) => format!("#{issue} to fix it"),
        (Some(issue), fixes) => format!("#{issue}, fixed by {}", fixes.join(", ")),
    };
    let held = if broken.went_on {
        "you went on anyway"
    } else {
        "nothing else lands until then"
    };
    let issue_url = r
        .repo
        .as_ref()
        .zip(broken.issue)
        .map(|(repo, n)| format!("https://github.com/{repo}/issues/{n}"));
    Item::new(
        format!("full:{}", r.common.display()),
        format!(
            "✕ {branch}'s full tests failed: {}",
            crate::merge_queue::full::named(&broken.names)
        ),
    )
    .detail(format!("{fix} · {held}"))
    .state(if broken.went_on {
        State::Idle
    } else {
        State::Attention
    })
    .data(serde_json::json!({
        "broken": {
            "common": r.common,
            "repo": r.name,
            "branch": branch,
            "url": broken.url,
            "issueUrl": issue_url,
            "held": !broken.went_on,
        },
        "search": format!("{} {}", r.name, broken.names.join(" ")),
    }))
}

/// The section of Switchboard's merge queue (src/merge_queue): what is
/// known of the default branch's full tests, then the PRs in
/// the train under test first, then those in the train ahead, then those
/// waiting, in order.
fn our_queue_items(r: &RepoLanding, tabs: &[ViewTab]) -> Vec<Item> {
    let q = &r.prs;
    let train = q.train.as_ref();
    let ahead = q.ahead.as_ref();
    let right = match (&q.held, train) {
        (Some(held), _) => format!("held: {held}"),
        (None, _) if q.failed.is_some() => {
            format!("last look failed: {}", q.failed.as_deref().unwrap_or(""))
        }
        (None, Some(t)) => {
            let mut words = format!(
                "{} queued · {} testing on {}",
                q.prs.len(),
                t.prs.len(),
                t.branch
            );
            if let Some(a) = ahead {
                words.push_str(&format!(" · {} next on {}", a.prs.len(), a.branch));
            }
            words
        }
        (None, None) => format!("{} queued", q.prs.len()),
    };
    let full = full_words(&q.full);
    let stopped = match (&q.held, &q.failed) {
        (Some(_), _) | (None, Some(_)) => right.as_str(),
        (None, None) => "",
    };
    let note = format!("{stopped}{full}");
    let mut items = vec![header(
        &format!("{}:prqueue", r.common.display()),
        &r.name,
        Way::SwitchboardQueue,
        r.branch.as_deref().unwrap_or("the default branch"),
        q.prs.len(),
        &format!("{right}{full}"),
        note.trim_start_matches(" · "),
    )];
    items.extend(q.full.broken.as_ref().map(|b| broken_item(r, b)));
    let mut ordered: Vec<&crate::merge_queue::Queued> =
        q.prs.iter().filter(|p| q.in_train(p.number)).collect();
    ordered.extend(q.prs.iter().filter(|p| q.in_ahead(p.number)));
    let waiting: Vec<&crate::merge_queue::Queued> =
        q.prs.iter().filter(|p| !q.testing(p.number)).collect();
    ordered.extend(&waiting);
    for (i, p) in ordered.iter().enumerate() {
        let tab = r
            .pr_tabs
            .get(&p.number)
            .and_then(|id| tabs.iter().find(|t| t.id == *id));
        let name = match tab {
            Some(t) => format!("#{} {}", p.number, t.name),
            None => format!("#{} {}", p.number, folder_of(Path::new(&p.path))),
        };
        let testing = q.testing(p.number);
        let step = match (train.filter(|_| q.in_train(p.number)), ahead) {
            (Some(t), _) => match &t.rerun {
                Some(rerun) => format!("running {} again on {}", rerun.names.join(", "), t.branch),
                None if t.full.is_some() => format!("full tests running on {}", t.branch),
                None => format!("testing on {}", t.branch),
            },
            (None, Some(a)) if q.in_ahead(p.number) => {
                let under: Vec<String> = train
                    .map(|t| t.prs.iter().map(|t| format!("#{}", t.number)).collect())
                    .unwrap_or_default();
                format!(
                    "testing next on {}, on top of {}",
                    a.branch,
                    under.join(", ")
                )
            }
            _ if q.full.holds().is_some_and(|b| !b.fixes.contains(&p.number)) => {
                "waiting for the full tests to be fixed".into()
            }
            _ => "waiting".into(),
        };
        let place = tab.map_or("no tab".to_string(), |t| format!("tab {}", t.index));
        let at = waiting.iter().position(|w| w.number == p.number);
        let mut item = Item::new(
            format!("prqueue:{}:{}", r.common.display(), p.number),
            format!("{}. {name}", i + 1),
        )
        .detail(format!("{step} · {place}"))
        .state(if tab.is_some_and(|t| t.waiting) {
            State::Attention
        } else if testing {
            State::Active
        } else {
            State::Idle
        })
        .data(serde_json::json!({
            "prqueue": {
                "common": r.common,
                "repo": r.repo,
                "number": p.number,
                "order": i + 1,
                "tab": tab.map(|t| t.id.to_string()),
                "testing": testing,
                "rerun": train.filter(|_| q.in_train(p.number)).is_some_and(|t| t.rerun.is_some()),
                "next": q.in_ahead(p.number) && !q.in_train(p.number),
                "train": train.filter(|_| q.in_train(p.number)).or(ahead.filter(|_| q.in_ahead(p.number))).map(|t| t.branch.clone()),
                "place": match train.filter(|_| q.in_train(p.number)) {
                    Some(t) => t.prs.iter().position(|x| x.number == p.number).map(|n| n + 1),
                    // Its place in line, as the PR board, CI and the
                    // sidebar say it.
                    None => q.line(p.number).map(|n| n as usize),
                },
                "since": train.filter(|_| q.in_train(p.number)).map(|t| t.since),
                // Its train's CI passed and the queue merges it, or has
                // failed to.
                "passed": train.filter(|_| q.in_train(p.number)).is_some_and(|t| t.passed),
                "mergeFailures": train.filter(|_| q.in_train(p.number)).map_or(0, |t| t.merge_failures),
                "ci": train.filter(|_| q.in_train(p.number)).or(ahead.filter(|_| q.in_ahead(p.number))).map(|t| serde_json::json!({
                    "since": t.since, "checks": t.checks, "full": t.full.is_some(),
                })),
                // The train under test, for one in the train built on it.
                "on": train.filter(|_| q.in_ahead(p.number) && !q.in_train(p.number)).map(|t| t.branch.clone()),
                // The PRs tested under it, those before it in line.
                "under": ordered[..i].iter().map(|o| o.number).collect::<Vec<_>>(),
                "held": q.held.is_some(),
                "waitsForFix": q.full.holds().is_some_and(|b| !b.fixes.contains(&p.number)),
                "record": r.pr_records.get(&p.number),
                "first": at == Some(0),
                "last": at.is_some_and(|a| a + 1 == waiting.len()),
                "url": r.repo.as_ref().map(|n| format!("https://github.com/{n}/pull/{}", p.number)),
            },
            "search": format!("{} #{} {}", r.name, p.number, p.path),
        }));
        if let Some(t) = tab {
            item = item.target(Target::Tab(t.id));
        }
        item.time = (p.since > 0).then_some(p.since);
        items.push(item);
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn at(id: u32, dirs: Vec<PathBuf>) -> TabPlace {
        TabPlace {
            id: TabId(id),
            dirs,
            panes: Vec::new(),
            sessions: Vec::new(),
        }
    }

    #[test]
    fn a_queued_pr_is_its_own_tab_s_even_where_tabs_share_a_directory() {
        let main = PathBuf::from("/w/repo");
        let tabs = vec![
            TabPlace {
                panes: vec![PaneId(1)],
                sessions: vec!["other".into()],
                ..at(1, vec![main.clone()])
            },
            TabPlace {
                panes: vec![PaneId(2), PaneId(3)],
                sessions: vec!["lander".into()],
                ..at(2, vec![main.clone()])
            },
        ];
        let roots: HashMap<TabId, PathBuf> =
            HashMap::from([(TabId(1), main.clone()), (TabId(2), main.clone())]);
        let queued = |session: Option<&str>, pane: Option<&str>| crate::merge_queue::Queued {
            path: main.to_string_lossy().into_owned(),
            session: session.map(str::to_string),
            pane: pane.map(str::to_string),
            ..Default::default()
        };
        assert_eq!(
            tab_of(&queued(Some("lander"), Some("%3")), &tabs, &roots),
            Some(TabId(2)),
            "the tab holding the entry's pane"
        );
        assert_eq!(
            tab_of(&queued(Some("lander"), None), &tabs, &roots),
            Some(TabId(2)),
            "the tab whose Claude runs the entry's session"
        );
        assert_eq!(
            tab_of(&queued(None, None), &tabs, &roots),
            None,
            "an entry naming neither, with two tabs in its directory"
        );
        let one: HashMap<TabId, PathBuf> = HashMap::from([(TabId(1), main.clone())]);
        assert_eq!(
            tab_of(&queued(None, None), &tabs[..1], &one),
            Some(TabId(1)),
            "an entry naming neither, with one tab there"
        );
    }

    #[test]
    fn a_heading_says_how_its_repository_lands_with_its_counts() {
        let repo = |method: &str| RepoLanding {
            common: PathBuf::from(format!("/{method}/.git")),
            repo: Some(format!("me/{method}")),
            name: format!("me/{method}"),
            branch: Some("main".into()),
            method: crate::repos::Way::parse(method),
            prs: Default::default(),
            full_tests: None,
            pr_tabs: HashMap::new(),
            pr_records: HashMap::new(),
        };
        let tabs: Vec<ViewTab> = Vec::new();
        let queued = |_: &str| vec![Item::new("https://pr/1", "1. #1 a PR")];
        let items = view_items(&[repo("github-queue")], &queued, &tabs, false);
        let heading = items.iter().find(|i| i.id.ends_with(":queue")).unwrap();
        assert_eq!(
            heading.title,
            "me/github-queue · lands by GitHub's merge queue"
        );
        assert_eq!(
            heading.data["words"],
            "lands by GitHub's merge queue  ·  done when GitHub merges its PR, then cleaned up"
        );
        assert_eq!(heading.data["right"], "1 in GitHub's queue");
    }

    #[test]
    fn a_train_goes_by_its_number_or_its_hash_s_first_four() {
        assert_eq!(train_name("ci/train-3"), "train 3");
        assert_eq!(train_name("ci/train-1a2b3c4d5e6f"), "train 1a2b");
    }

    #[test]
    fn failed_full_tests_are_a_row_and_a_pass_is_said_while_the_view_is_in_front() {
        use crate::merge_queue::{Queue, full};
        let repo = |full: full::Full| RepoLanding {
            common: PathBuf::from("/r/.git"),
            repo: Some("me/r".into()),
            name: "me/r".into(),
            branch: Some("main".into()),
            method: Some(Way::SwitchboardQueue),
            prs: Queue {
                full,
                ..Queue::default()
            },
            full_tests: Some("full.yml".into()),
            pr_tabs: HashMap::new(),
            pr_records: HashMap::new(),
        };
        let items = |full: full::Full, keep| view_items(&[repo(full)], &|_| Vec::new(), &[], keep);
        let passed = full::Full {
            passed: Some(full::Passed {
                at: util::now_ms() - 2 * 3_600_000,
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(items(passed.clone(), false).is_empty(), "nothing lands");
        let shown = items(passed, true);
        assert_eq!(shown.len(), 1);
        let right = shown[0].data["right"].as_str().unwrap();
        assert!(right.contains("full tests passed 2h ago"), "{right}");
        let mut broken = full::Broken {
            names: vec!["phone::stops".into()],
            issue: Some(31),
            fixes: vec![40],
            ..Default::default()
        };
        let of = |b: &full::Broken| full::Full {
            broken: Some(b.clone()),
            ..Default::default()
        };
        let shown = items(of(&broken), false);
        assert_eq!(shown[1].title, "✕ main's full tests failed: stops");
        assert!(shown[1].detail.starts_with("#31, fixed by #40"));
        assert_eq!(shown[1].state, State::Attention);
        assert_eq!(shown[1].data["broken"]["held"], true);
        broken.went_on = true;
        let shown = items(of(&broken), false);
        assert_eq!(shown[1].data["broken"]["held"], false);
    }

    #[test]
    fn switchboard_s_merge_queue_is_a_section_the_train_first() {
        use crate::merge_queue::{Queue, Queued, Tested, Train};
        let queued = |number: u64| Queued {
            number,
            since: 1,
            path: format!("/w/{number}"),
            ..Queued::default()
        };
        let repo = RepoLanding {
            common: PathBuf::from("/r/.git"),
            repo: Some("me/r".into()),
            name: "me/r".into(),
            branch: Some("main".into()),
            method: Some(crate::repos::Way::AutoMerge),
            prs: Queue {
                prs: vec![queued(5), queued(6), queued(7)],
                train: Some(Train {
                    branch: "ci/train-abc".into(),
                    prs: vec![Tested {
                        number: 6,
                        head: "h".into(),
                    }],
                    ..Train::default()
                }),
                ..Queue::default()
            },
            full_tests: None,
            pr_tabs: HashMap::from([(6, TabId(2))]),
            pr_records: HashMap::new(),
        };
        let tabs = vec![ViewTab {
            id: TabId(2),
            index: 2,
            name: "six".into(),
            waiting: false,
            landed: None,
            merged_at: None,
            working: false,
        }];
        let items = view_items(&[repo], &|_| Vec::new(), &tabs, false);
        let titles: Vec<&str> = items.iter().map(|i| i.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "me/r · lands by Switchboard's merge queue",
                "1. #6 six",
                "2. #5 5",
                "3. #7 7"
            ]
        );
        assert_eq!(
            items[0].data["right"],
            "3 queued · 1 testing on ci/train-abc"
        );
        assert_eq!(items[1].detail, "testing on ci/train-abc · tab 2");
        let q = &items[2].data["prqueue"];
        assert_eq!(
            (&q["first"], &q["last"], &q["testing"]),
            (&json!(true), &json!(false), &json!(false))
        );
        assert_eq!(items[3].data["prqueue"]["last"], json!(true));
    }

    #[test]
    fn the_train_ahead_shows_after_the_train_under_test() {
        use crate::merge_queue::{Queue, Queued, Tested, Train};
        let queued = |number: u64| Queued {
            number,
            path: format!("/w/{number}"),
            ..Queued::default()
        };
        let train = |branch: &str, numbers: &[u64]| Train {
            branch: branch.into(),
            prs: numbers
                .iter()
                .map(|n| Tested {
                    number: *n,
                    head: "h".into(),
                })
                .collect(),
            ..Train::default()
        };
        let repo = RepoLanding {
            common: PathBuf::from("/r/.git"),
            repo: Some("me/r".into()),
            name: "me/r".into(),
            branch: Some("main".into()),
            method: Some(crate::repos::Way::AutoMerge),
            prs: Queue {
                prs: [5, 6, 7, 8, 9].map(queued).to_vec(),
                train: Some(train("ci/train-abc", &[5, 6])),
                ahead: Some(train("ci/train-def", &[8])),
                ..Queue::default()
            },
            full_tests: None,
            pr_tabs: HashMap::new(),
            pr_records: HashMap::new(),
        };
        let items = view_items(&[repo], &|_| Vec::new(), &[], false);
        let titles: Vec<&str> = items[1..].iter().map(|i| i.title.as_str()).collect();
        assert_eq!(
            titles,
            ["1. #5 5", "2. #6 6", "3. #8 8", "4. #7 7", "5. #9 9"]
        );
        assert_eq!(
            items[0].data["right"],
            "5 queued · 2 testing on ci/train-abc · 1 next on ci/train-def"
        );
        assert_eq!(
            items[3].detail,
            "testing next on ci/train-def, on top of #5, #6 · no tab"
        );
        assert_eq!(items[3].data["prqueue"]["testing"], json!(true));
        assert_eq!(items[4].data["prqueue"]["first"], json!(true));
    }

    #[test]
    fn a_train_running_its_failed_jobs_again_says_so_naming_them() {
        use crate::merge_queue::{Queue, Queued, Rerun, Tested, Train};
        let repo = RepoLanding {
            common: PathBuf::from("/r/.git"),
            repo: Some("me/r".into()),
            name: "me/r".into(),
            branch: Some("main".into()),
            method: Some(crate::repos::Way::AutoMerge),
            prs: Queue {
                prs: vec![Queued {
                    number: 6,
                    path: "/w/6".into(),
                    ..Queued::default()
                }],
                train: Some(Train {
                    branch: "ci/train-abc".into(),
                    prs: vec![Tested {
                        number: 6,
                        head: "h".into(),
                    }],
                    rerun: Some(Rerun {
                        run: "77".into(),
                        names: vec!["Tests (macOS arm64, 1 of 2)".into()],
                        job: Some("9".into()),
                    }),
                    ..Train::default()
                }),
                ..Queue::default()
            },
            full_tests: None,
            pr_tabs: HashMap::new(),
            pr_records: HashMap::new(),
        };
        let items = view_items(&[repo], &|_| Vec::new(), &[], false);
        assert_eq!(
            items[1].detail,
            "running Tests (macOS arm64, 1 of 2) again on ci/train-abc · no tab"
        );
    }
}

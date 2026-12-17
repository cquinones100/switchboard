//! What the tab bar knows about each directory, and the lookups behind it:
//! tmux/path-facts.sh's answer per directory (its color, its label with no
//! name set, its PR), tmux/window-pr.sh's PR per repository and branch, and
//! tmux/ticket-title.sh's title per ticket (and, for a branch `wt --issue`
//! started, its GitHub issue's title, under the issue's reference), kept in
//! memory by the server, and the PRs and titles found in one file under
//! `~/.cache` (`saved`, `restore`), as the scripts kept them in files
//! there, so a restart shows them at once rather than asking GitHub and
//! Linear again for every tab.
//!
//! A branch's PR is looked for where `github::branch_pr` looks: in origin
//! and, in a fork's clone, the project its `upstream` remote names, so a PR
//! opened from your fork against the project is the tab's too. The
//! repository it was found in is kept with its number, so what the sidebar
//! asks of it (`sources::prs`) is asked of that repository.
//!
//! A directory's answer is kept while its branch stays the one it was
//! worked out on: ten minutes once it has a PR, whose number never changes,
//! one minute before. Working it out reads git's files and nothing else; a PR or title
//! not known yet, or gone stale, is asked for in the background (an `Ask`,
//! which the server runs off its task and answers with an `Answer`), and
//! what was known goes out meanwhile, so a tab is never held up by the
//! network. When an answer changes what is known, every directory's answer
//! is dropped, as the scripts emptied path-facts.sh's cache before renaming
//! the tabs, so a PR number or title shows as soon as it is known.
//!
//! A branch with no PR known is asked about again at once when the PR
//! board, which searches your open PRs every couple of minutes anyway,
//! shows one of yours from a branch of that name (`ask_soon`, from
//! `sources::serve`'s `name_tabs_from_board`); the branch's own lookup
//! still says which PR is its, so the board never names one itself.
//!
//! How long each lookup's answer holds is the scripts' own: a PR found, or a
//! title, for a day (an issue's title ten minutes, so its tab follows it as
//! it is edited on GitHub, within twenty once its branch has a PR, whose
//! directory's answer itself holds ten); no such ticket for an hour,
//! since that is usually a branch that only looks like it names one. No PR
//! holds five minutes, where the scripts' held one, since a branch with none was
//! asked about every minute a tab, which added up to hundreds of GitHub's
//! requests an hour; the PR board finds a new one sooner. A lookup that
//! fails (no network, no token, a rate limit) keeps what was known and is
//! tried again in a minute, so a blip never blanks a title already shown.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::color::{self, Rgb, TabColors, Tint};
use super::git::{self, GitPlace};
use super::label;
use crate::integrations::github::{self, Repo};
use crate::integrations::linear;
use crate::settings::Key;
use crate::tickets::{self, Source, Ticket};
use crate::{net, settings};

/// How long a directory's answer holds once it has a PR, and before.
pub const FACTS_FOUND: Duration = Duration::from_secs(600);
pub const FACTS_MISSING: Duration = Duration::from_secs(60);
/// How long a PR found, or the lack of one, holds (window-pr.sh).
const PR_FOUND: Duration = Duration::from_secs(24 * 3600);
const PR_MISSING: Duration = Duration::from_secs(300);
/// How long a ticket's title, or there being no such ticket, holds
/// (ticket-title.sh).
const TITLE_FOUND: Duration = Duration::from_secs(24 * 3600);
const TITLE_MISSING: Duration = Duration::from_secs(3600);
/// How long a GitHub issue's title holds, shorter than a ticket's, since
/// the tab working on it follows its title as it changes.
const ISSUE_TITLE_FOUND: Duration = Duration::from_secs(600);
/// When a lookup that failed is tried again.
const RETRY: Duration = Duration::from_secs(60);
/// A lookup not answered in this long is taken as lost and asked again, as
/// the scripts gave up a lock nobody had touched in two minutes.
const LOST: Duration = Duration::from_secs(120);
/// How often the settings are read again.
const SETTINGS_EVERY: Duration = Duration::from_secs(2);
/// How long a directory no tab has shown is remembered.
const FORGET: Duration = Duration::from_secs(3600);

/// The settings the names follow, as last read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Switches {
    /// `github`: PR numbers.
    pub github: bool,
    /// The ticket sources whose setting is on, whose tickets' titles name
    /// tabs.
    pub tickets: tickets::Set,
    /// `tab_lookups`: PRs and tickets in tab names.
    pub lookups: bool,
    /// `tab_colors`.
    pub colors: TabColors,
}

impl Default for Switches {
    fn default() -> Switches {
        Switches {
            github: true,
            tickets: tickets::Set::all(),
            lookups: true,
            colors: TabColors::default(),
        }
    }
}

impl Switches {
    /// Read from the settings file now, so a change made in Settings or by
    /// hand reaches the tabs within `SETTINGS_EVERY`.
    pub fn read() -> Switches {
        let all = settings::read_settings();
        let on = |key: Key| {
            all.iter()
                .find(|o| o.key == key.as_str())
                .is_none_or(|o| o.is_on())
        };
        Switches {
            github: on(Key::GITHUB),
            tickets: tickets::Set::of(|s| on(s.setting())),
            lookups: on(Key::TAB_LOOKUPS),
            colors: TabColors::of(
                all.iter()
                    .find(|o| o.key == Key::TAB_COLORS.as_str())
                    .map(|o| &o.value),
            ),
        }
    }

    fn prs(self) -> bool {
        self.lookups && self.github
    }

    /// Whether a ticket of `source`'s (`Ticket::source`) is named.
    fn tickets_of(self, source: Source) -> bool {
        self.lookups && self.tickets.has(source)
    }
}

/// What the tab bar shows for one directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// Its accent color (the setting not applied).
    pub color: Rgb,
    /// The tint its key hashes to, which a tab opening there starts from.
    pub tint: Tint,
    /// Its label when the tab has no name of its own.
    pub label: String,
    /// Its branch's pull request.
    pub pr: Option<u64>,
    /// The repository that PR is in, where its lookup found it; `None` for
    /// a `wtpr` directory's number, or one kept by a build that didn't say,
    /// which is its directory's origin's.
    pub pr_repo: Option<Repo>,
    /// That PR's title, once its lookup has answered.
    pub pr_title: Option<String>,
    /// Whether that PR is yours and not a fork's (`BranchPr::yours`).
    pub pr_yours: bool,
    /// What `label` is without a PR's title, when only a PR's title can
    /// name the tab (no ticket names it): the directory's name, which the
    /// tab's current PR's title takes the place of once known (`Server::tab_label`).
    pub untitled: Option<String>,
    /// The ticket its branch is for: the GitHub issue it was started for,
    /// else the Linear ticket it names, while its service's lookups are on
    /// and once its title is known.
    pub ticket: Option<Ticket>,
}

/// A branch's PR as its lookup found it: its number, the repository it is
/// in (`None` for one kept by a build before that said, asked again), and
/// its title (`None` for one kept by a build before that kept it).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BranchPr {
    pub number: u64,
    pub repo: Option<Repo>,
    pub title: Option<String>,
    /// Whether its lookup said you opened it, from a branch of the
    /// repository itself rather than a fork's (`PullRequest::yours`).
    pub yours: bool,
}

struct Kept {
    facts: Facts,
    /// The branch it was worked out on (`None` outside a repository).
    branch: Option<String>,
    switches: Switches,
    at: Instant,
}

/// A lookup's answer, and when to ask again.
struct Known<T> {
    value: T,
    next: Instant,
    /// When it was last asked for, while that is unanswered.
    asked: Option<Instant>,
}

impl<T> Known<T> {
    /// Whether to ask now, marking it asked if so.
    fn due(&mut self, now: Instant) -> bool {
        let waiting = self.asked.is_some_and(|at| now.duration_since(at) < LOST);
        if waiting || now < self.next {
            return false;
        }
        self.asked = Some(now);
        true
    }
}

/// A lookup to run in the background.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The PR for `branch` in the repository whose shared git directory is
    /// `repo`, asked from `dir`, a checkout of it: by the branch, or, with
    /// `by_number`, by the number a `wtpr` directory carries, where the
    /// repository it is in is plain.
    Pr {
        dir: PathBuf,
        repo: PathBuf,
        branch: String,
        by_number: bool,
    },
    /// A ticket's title, by `Ticket::arg` (`ENG-42`, `owner/repo#12`).
    Title { id: String },
}

/// What a lookup found: `Err` when it failed, which keeps what was known.
#[derive(Clone, Debug)]
pub enum Answer {
    Pr {
        repo: PathBuf,
        branch: String,
        found: Result<Option<BranchPr>, String>,
    },
    Title {
        id: String,
        found: Result<Option<String>, String>,
    },
}

impl Ask {
    /// Runs the lookup, through GitHub's and Linear's APIs.
    pub async fn run(self) -> Answer {
        match self {
            Ask::Pr {
                dir,
                repo,
                branch,
                by_number,
            } => {
                // By the branch, a `wtpr` directory's too in a fork's clone,
                // where its number alone can't say which repository's it is.
                let source = "tab name: PR";
                let lookup = if by_number {
                    github::branch_pr(&dir, source).await
                } else {
                    github::branch_pr_by_branch(&dir, source).await
                };
                let found = match lookup {
                    Ok(pr) => Ok(pr.map(|(repo, p)| BranchPr {
                        number: p.number,
                        repo: Some(repo),
                        title: Some(p.title),
                        yours: p.yours,
                    })),
                    // A service's failure keeps what was known; anything else
                    // (no origin, a remote not on GitHub) is a definite "no
                    // PR", as gh failing was to window-pr.sh.
                    Err(e) if net::kind_of(&e).is_some() => Err(e.to_string()),
                    Err(_) => Ok(None),
                };
                Answer::Pr {
                    repo,
                    branch,
                    found,
                }
            }
            Ask::Title { id } => {
                let found = match crate::autopilot::issues::parse_reference(&id) {
                    Some((repo, number)) => {
                        github::issue_title(&repo, number, "tab name: issue title").await
                    }
                    None => linear::ticket(&id, "tab name: ticket title")
                        .await
                        .map(|t| t.map(|t| t.title)),
                };
                Answer::Title {
                    id,
                    found: found.map_err(|e| e.to_string()),
                }
            }
        }
    }
}

/// The tab bar's memory: each directory's answer and each lookup's.
#[derive(Default)]
pub struct Names {
    kept: HashMap<PathBuf, Kept>,
    prs: HashMap<(PathBuf, String), Known<Option<BranchPr>>>,
    titles: HashMap<String, Known<Option<String>>>,
    switches: Switches,
    switches_read: Option<Instant>,
    /// Set by `set_switches`: the settings file isn't read.
    pinned: bool,
}

impl Names {
    /// The settings as last read, read again when `SETTINGS_EVERY` has passed.
    pub fn switches(&mut self, now: Instant) -> Switches {
        if !self.pinned
            && self
                .switches_read
                .is_none_or(|at| now.duration_since(at) >= SETTINGS_EVERY)
        {
            self.switches = Switches::read();
            self.switches_read = Some(now);
        }
        self.switches
    }

    /// The settings as last read, without reading them.
    pub fn last_switches(&self) -> Switches {
        self.switches
    }

    /// Sets the settings for good, rather than reading them: for tests.
    pub fn set_switches(&mut self, switches: Switches) {
        self.switches = switches;
        self.pinned = true;
    }

    /// The branch `dir` was last worked out on, from what is kept, reading
    /// nothing (`HEAD` when detached).
    pub fn branch(&self, dir: &Path) -> Option<&str> {
        self.kept.get(dir)?.branch.as_deref()
    }

    /// A ticket's title as last found, by `Ticket::arg`, asking for nothing.
    pub fn title_known(&self, id: &str) -> Option<String> {
        self.titles.get(id)?.value.clone()
    }

    /// What the tab bar shows for `dir`, and the lookups to start for it.
    pub fn facts(&mut self, dir: &Path, now: Instant) -> (Facts, Vec<Ask>) {
        let switches = self.switches(now);
        let place = git::locate(dir);
        let branch = place.as_ref().map(|p| p.branch.clone());
        if let Some(kept) = self.kept.get_mut(dir) {
            let holds = if kept.facts.pr.is_some() {
                FACTS_FOUND
            } else {
                FACTS_MISSING
            };
            if kept.branch == branch
                && kept.switches == switches
                && now.duration_since(kept.at) < holds
            {
                return (kept.facts.clone(), Vec::new());
            }
        }
        let mut asks = Vec::new();
        let facts = self.work_out(dir, place.as_ref(), switches, now, &mut asks);
        self.kept.insert(
            dir.to_path_buf(),
            Kept {
                facts: facts.clone(),
                branch,
                switches,
                at: now,
            },
        );
        (facts, asks)
    }

    fn work_out(
        &mut self,
        dir: &Path,
        place: Option<&GitPlace>,
        switches: Switches,
        now: Instant,
        asks: &mut Vec<Ask>,
    ) -> Facts {
        let name = color::dir_name(dir);
        let tint = color::tint_of(&color::color_key(&name, place));
        let color = color::tab_color(tint, switches.colors.shade);
        let window = color::window_name(&name, place);

        // The issue the branch was started for (`wt --issue`'s
        // `branch.<branch>.wtnIssue`, else an `issue/<n>-` branch of
        // origin's), its title asked for under its reference
        // (`<owner>/<repo>#<n>`); else the Linear ticket it names, any team
        // key: a branch that only looks like a ticket is harmless, Linear
        // having no such ticket, and the name is used as usual.
        let ticket = place.filter(|p| p.on_branch()).and_then(|p| {
            Source::all()
                .filter(|s| switches.tickets_of(*s))
                .find_map(|s| tickets::titled_by_branch(dir, &p.common_dir, &p.branch, s))
        });
        let title = ticket
            .as_ref()
            .and_then(|t| self.title_of(&t.arg(), now, asks));
        // A `wtpr` worktree carries its number in its directory's name, which
        // needs no lookup, its repository its origin, or the one its review
        // folder names. In a fork's clone it may be upstream's or origin's,
        // which the number can't say, so its branch's PR is asked for, the
        // number shown meanwhile, and its repository taken when that PR is
        // the one numbered; elsewhere its PR is asked for by its number, for
        // its title.
        let pr = if !switches.prs() {
            None
        } else if let Some(n) = github::pr_number_from_dir(dir) {
            let reviewed = github::reviewed_repo(dir);
            let in_a_fork_s_clone =
                reviewed.is_none() && crate::sources::repo::remotes_of(dir).upstream.is_some();
            let found = place
                .and_then(|p| self.branch_pr(dir, p, !in_a_fork_s_clone, now, asks))
                .filter(|found| found.number == n);
            let repo = match reviewed {
                Some(repo) => Some(repo),
                None => found
                    .as_ref()
                    .filter(|_| in_a_fork_s_clone)
                    .and_then(|found| found.repo.clone()),
            };
            Some(BranchPr {
                number: n,
                repo,
                yours: found.as_ref().is_some_and(|found| found.yours),
                title: found.and_then(|found| found.title),
            })
        } else {
            place.and_then(|p| self.branch_pr(dir, p, false, now, asks))
        };
        let (pr, pr_repo, pr_title, pr_yours) = match pr {
            Some(found) => (Some(found.number), found.repo, found.title, found.yours),
            None => (None, None, None, false),
        };

        // The ticket once its service confirms it, else the PR's title once
        // known, else the directory's name. An issue the branch was started
        // for keeps the directory's name until its title is known, never the
        // PR's; a Linear ID read from the branch's name may be no ticket at
        // all (`patch-1`), so the PR's title names the tab until Linear
        // confirms it.
        let issue_pending =
            ticket.as_ref().is_some_and(Ticket::named_before_its_title) && title.is_none();
        let named_by_ticket = ticket.is_some() && title.is_some();
        let untitled =
            (!named_by_ticket && !issue_pending).then(|| label::facts_label(&window, None));
        let number = ticket.as_ref().and_then(Ticket::number);
        let label = match (&ticket, &title, &pr_title) {
            (Some(_), Some(title), _) if let Some(number) = number => {
                label::issue_label(number, title)
            }
            (Some(t), Some(title), _) => {
                label::facts_label(&window, Some((t.short().as_str(), title.as_str())))
            }
            (_, _, Some(pr_title)) if !issue_pending => label::pr_label(&window, pr_title),
            _ => label::facts_label(&window, None),
        };
        Facts {
            color,
            tint,
            label,
            pr,
            pr_repo,
            pr_title,
            pr_yours,
            untitled,
            // Only once its service confirms it with a title, so a branch
            // that only looks like a ticket names none.
            ticket: ticket.filter(|_| title.is_some()),
        }
    }

    /// The title of a Linear ticket or a GitHub issue (`id`, its reference)
    /// as last found, asking for it in the background when it is due.
    fn title_of(&mut self, id: &str, now: Instant, asks: &mut Vec<Ask>) -> Option<String> {
        let known = self.titles.entry(id.to_string()).or_insert(Known {
            value: None,
            next: now,
            asked: None,
        });
        if known.due(now) {
            asks.push(Ask::Title { id: id.to_string() });
        }
        known.value.clone()
    }

    /// The PR of the branch `place` is on, as last found, asking for it in
    /// the background when it is due. Keyed on the repository rather than
    /// the worktree, so a ticket's worktree and a wtpr one on the same
    /// branch share one answer.
    fn branch_pr(
        &mut self,
        dir: &Path,
        place: &GitPlace,
        by_number: bool,
        now: Instant,
        asks: &mut Vec<Ask>,
    ) -> Option<BranchPr> {
        if !place.on_branch() {
            return None;
        }
        let key = (place.common_dir.clone(), place.branch.clone());
        let known = self.prs.entry(key).or_insert(Known {
            value: None,
            next: now,
            asked: None,
        });
        if known.due(now) {
            asks.push(Ask::Pr {
                dir: dir.to_path_buf(),
                repo: place.common_dir.clone(),
                branch: place.branch.clone(),
                by_number,
            });
        }
        known.value.clone()
    }

    /// Asks for a branch's PR on the next naming, when none is known for it:
    /// the PR board shows one of yours from a branch of that name, which the
    /// branch's own lookup, looking where it does, then finds and takes, so
    /// a new PR shows within a board's look rather than five minutes. Gives
    /// whether it will be asked, every directory's answer then dropped.
    pub fn ask_soon(&mut self, repo: &Path, branch: &str, now: Instant) -> bool {
        let Some(known) = self.prs.get_mut(&(repo.to_path_buf(), branch.to_string())) else {
            return false;
        };
        if known.value.is_some() || known.asked.is_some() || known.next <= now {
            return false;
        }
        known.next = now;
        self.kept.clear();
        true
    }

    /// Takes a lookup's answer in. Gives whether it changed what is known,
    /// in which case every directory's answer has been dropped and the tabs
    /// should be named again.
    pub fn answer(&mut self, answer: Answer, now: Instant) -> bool {
        let changed = match answer {
            Answer::Pr {
                repo,
                branch,
                found,
            } => {
                let known = self.prs.entry((repo, branch)).or_insert(Known {
                    value: None,
                    next: now,
                    asked: None,
                });
                take(known, found, now, PR_FOUND, PR_MISSING)
            }
            Answer::Title { id, found } => {
                // An issue's title is asked again sooner, so a tab follows
                // its title as it is edited on GitHub.
                let found_for = if crate::autopilot::issues::parse_reference(&id).is_some() {
                    ISSUE_TITLE_FOUND
                } else {
                    TITLE_FOUND
                };
                let known = self.titles.entry(id).or_insert(Known {
                    value: None,
                    next: now,
                    asked: None,
                });
                take(known, found, now, found_for, TITLE_MISSING)
            }
        };
        if changed {
            self.kept.clear();
        }
        changed
    }

    /// Forgets directories not looked at in an hour.
    pub fn prune(&mut self, now: Instant) {
        self.kept
            .retain(|_, kept| now.duration_since(kept.at) < FORGET);
    }

    /// The PRs and titles found, to keep across a restart, each with the
    /// time (seconds since the epoch, `epoch` being now) it holds until.
    pub fn saved(&self, now: Instant, epoch: i64) -> Value {
        let until = |next: Instant| {
            epoch + i64::try_from(next.saturating_duration_since(now).as_secs()).unwrap_or(0)
        };
        let mut prs: Vec<Value> = self
            .prs
            .iter()
            .filter_map(|((repo, branch), known)| {
                let found = known.value.as_ref()?;
                let mut entry = json!({
                    "repo": repo.to_string_lossy(),
                    "branch": branch,
                    "pr": found.number,
                    "until": until(known.next),
                });
                if let Some(at) = &found.repo {
                    entry["in"] = json!(at.to_string());
                }
                if let Some(title) = &found.title {
                    entry["title"] = json!(title);
                }
                entry["yours"] = json!(found.yours);
                Some(entry)
            })
            .collect();
        let mut titles: Vec<Value> = self
            .titles
            .iter()
            .filter_map(|(id, known)| {
                Some(json!({
                    "id": id,
                    "title": known.value.as_ref()?,
                    "until": until(known.next),
                }))
            })
            .collect();
        // In a steady order, so the file changes only when what it says does.
        prs.sort_by_key(|p| (p["repo"].to_string(), p["branch"].to_string()));
        titles.sort_by_key(|t| t["id"].to_string());
        json!({ "prs": prs, "titles": titles })
    }

    /// Takes in what `saved` kept, but what no longer holds, each asked for
    /// again when it would have been.
    pub fn restore(&mut self, saved: &Value, now: Instant, epoch: i64) {
        let next = |entry: &Value| {
            let until = entry.get("until")?.as_i64().filter(|u| *u > epoch)?;
            Some(now + Duration::from_secs(u64::try_from(until - epoch).ok()?))
        };
        let entries = |key: &str| saved.get(key).and_then(Value::as_array).cloned();
        for entry in entries("prs").unwrap_or_default() {
            let (Some(repo), Some(branch), Some(pr), Some(next)) = (
                entry.get("repo").and_then(Value::as_str),
                entry.get("branch").and_then(Value::as_str),
                entry.get("pr").and_then(Value::as_u64),
                next(&entry),
            ) else {
                continue;
            };
            // One kept without the repository it is in, its title or whether
            // it is yours, by a build before that kept them, shows at once
            // and is asked about again now.
            let at = entry
                .get("in")
                .and_then(Value::as_str)
                .and_then(github::parse_name_with_owner);
            let titled = entry.get("title").and_then(Value::as_str).is_some();
            let yours = entry.get("yours").and_then(Value::as_bool);
            let next = if at.is_some() && titled && yours.is_some() {
                next
            } else {
                now
            };
            self.prs
                .entry((PathBuf::from(repo), branch.to_string()))
                .or_insert(Known {
                    value: Some(BranchPr {
                        number: pr,
                        repo: at,
                        title: entry
                            .get("title")
                            .and_then(Value::as_str)
                            .map(str::to_string),
                        yours: yours == Some(true),
                    }),
                    next,
                    asked: None,
                });
        }
        for entry in entries("titles").unwrap_or_default() {
            let (Some(id), Some(title), Some(next)) = (
                entry.get("id").and_then(Value::as_str),
                entry.get("title").and_then(Value::as_str),
                next(&entry),
            ) else {
                continue;
            };
            self.titles.entry(id.to_string()).or_insert(Known {
                value: Some(title.to_string()),
                next,
                asked: None,
            });
        }
    }
}

// An answer into what is known: a definite one replaces it and holds for
// `found` or `missing`; a failure keeps it and is tried again in `RETRY`.
fn take<T: PartialEq>(
    known: &mut Known<Option<T>>,
    found: Result<Option<T>, String>,
    now: Instant,
    found_for: Duration,
    missing_for: Duration,
) -> bool {
    known.asked = None;
    match found {
        Ok(value) => {
            known.next = now
                + if value.is_some() {
                    found_for
                } else {
                    missing_for
                };
            let changed = known.value != value;
            known.value = value;
            changed
        }
        Err(_) => {
            known.next = now + RETRY;
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::git::tests::{Scratch, repo};
    use super::*;
    use crate::worktree::git_scratch;

    fn names(switches: Switches) -> (Names, Instant) {
        let now = Instant::now();
        let mut names = Names::default();
        names.set_switches(switches);
        (names, now)
    }

    fn found(number: u64, repo: &str) -> Result<Option<BranchPr>, String> {
        Ok(Some(BranchPr {
            number,
            repo: github::parse_name_with_owner(repo),
            title: None,
            yours: false,
        }))
    }

    fn titled(number: u64, repo: &str, title: &str) -> Result<Option<BranchPr>, String> {
        Ok(Some(BranchPr {
            number,
            repo: github::parse_name_with_owner(repo),
            title: Some(title.into()),
            yours: false,
        }))
    }

    #[test]
    fn what_was_found_is_kept_across_a_restart_until_it_would_be_asked_again() {
        let now = Instant::now();
        let mut names = Names::default();
        names.answer(
            Answer::Pr {
                repo: PathBuf::from("/r/.git"),
                branch: "eng-42".into(),
                found: titled(12, "acme/upstream", "Fix the login"),
            },
            now,
        );
        names.answer(
            Answer::Title {
                id: "ENG-42".into(),
                found: Ok(Some("Fix the login".into())),
            },
            now,
        );
        names.answer(
            Answer::Title {
                id: "ENG-7".into(),
                found: Ok(None),
            },
            now,
        );
        let saved = names.saved(now, 1_000);
        assert_eq!(saved["prs"][0]["pr"], 12);
        assert_eq!(saved["prs"][0]["in"], "acme/upstream");
        assert_eq!(saved["prs"][0]["title"], "Fix the login");
        assert_eq!(saved["prs"][0]["until"], 1_000 + 24 * 3600);
        assert_eq!(
            saved["titles"].as_array().unwrap().len(),
            1,
            "no title, nothing kept"
        );

        // After a restart an hour on: known at once, asked again only when due.
        let later = Instant::now();
        let mut again = Names::default();
        again.restore(&saved, later, 1_000 + 3600);
        let pr = &again.prs[&(PathBuf::from("/r/.git"), "eng-42".to_string())];
        assert_eq!(
            pr.value,
            titled(12, "acme/upstream", "Fix the login").unwrap()
        );
        assert!(pr.next > later + Duration::from_secs(22 * 3600));
        assert_eq!(
            again.titles["ENG-42"].value.as_deref(),
            Some("Fix the login")
        );
        // A day and more on, none of it holds.
        let mut stale = Names::default();
        stale.restore(&saved, later, 1_000 + 25 * 3600);
        assert!(stale.prs.is_empty() && stale.titles.is_empty());

        // One a build before kept, which didn't say which repository it is
        // in, shows at once and is asked about again now.
        let mut older = saved.clone();
        older["prs"][0].as_object_mut().unwrap().remove("in");
        older["prs"][0].as_object_mut().unwrap().remove("title");
        let mut again = Names::default();
        again.restore(&older, later, 1_000 + 3600);
        let pr = again
            .prs
            .get_mut(&(PathBuf::from("/r/.git"), "eng-42".to_string()))
            .unwrap();
        assert_eq!(
            pr.value,
            Some(BranchPr {
                number: 12,
                repo: None,
                title: None,
                yours: false,
            })
        );
        assert!(pr.due(later));

        // One kept with its repository but no title is asked about now too.
        let mut untitled = saved.clone();
        untitled["prs"][0].as_object_mut().unwrap().remove("title");
        let mut again = Names::default();
        again.restore(&untitled, later, 1_000 + 3600);
        let pr = again
            .prs
            .get_mut(&(PathBuf::from("/r/.git"), "eng-42".to_string()))
            .unwrap();
        assert_eq!(pr.value, found(12, "acme/upstream").unwrap());
        assert!(pr.due(later));
    }

    #[test]
    fn a_branch_with_no_pr_is_asked_about_again_at_once_when_the_board_shows_one() {
        let scratch = Scratch::new("names-board");
        let dir = scratch.0.join("app");
        repo(&dir);
        git_scratch(&dir, &["checkout", "-q", "-b", "cache"]);
        let (mut names, now) = names(Switches::default());
        let repo_dir = dir.join(".git");
        assert!(!names.ask_soon(&repo_dir, "cache", now), "never asked yet");
        assert_eq!(names.facts(&dir, now).1.len(), 1, "its first ask");
        assert!(!names.ask_soon(&repo_dir, "cache", now), "still waiting");
        let none = Answer::Pr {
            repo: repo_dir.clone(),
            branch: "cache".into(),
            found: Ok(None),
        };
        names.answer(none, now);
        let later = now + Duration::from_secs(90);
        assert_eq!(
            names.facts(&dir, later).1,
            Vec::new(),
            "none for five minutes"
        );
        assert!(names.ask_soon(&repo_dir, "cache", later));
        assert_eq!(names.facts(&dir, later).1.len(), 1, "asked at once");
    }

    #[test]
    fn a_ticket_branch_asks_for_its_pr_and_title_and_shows_them_once_known() {
        let scratch = Scratch::new("names");
        let dir = scratch.0.join("app");
        repo(&dir);
        git_scratch(&dir, &["checkout", "-q", "-b", "eng-42-fix-login"]);
        let (mut names, now) = names(Switches::default());

        let (facts, asks) = names.facts(&dir, now);
        assert_eq!(facts.label, "app:eng-42-fix-login");
        assert_eq!(facts.pr, None);
        assert_eq!(
            facts.color,
            color::accent_color("app | branch:eng-42-fix-login", color::Shade::Soft)
        );
        let repo_dir = dir.join(".git");
        assert_eq!(
            asks,
            vec![
                Ask::Title {
                    id: "ENG-42".into()
                },
                Ask::Pr {
                    dir: dir.clone(),
                    repo: repo_dir.clone(),
                    branch: "eng-42-fix-login".into(),
                    by_number: false,
                },
            ]
        );
        // Asked once: the answer is awaited, not asked for again.
        let later = now + FACTS_MISSING + Duration::from_secs(1);
        assert_eq!(names.facts(&dir, later).1, Vec::new());

        let title = Answer::Title {
            id: "ENG-42".into(),
            found: Ok(Some("Fix the login".into())),
        };
        assert!(names.answer(title, now));
        let pr = Answer::Pr {
            repo: repo_dir.clone(),
            branch: "eng-42-fix-login".into(),
            found: titled(12, "acme/app", "Log in again after a timeout"),
        };
        assert!(names.answer(pr, now));
        let (facts, asks) = names.facts(&dir, now);
        assert_eq!(
            facts.label, "ENG-42: Fix the login",
            "the ticket's, not the PR's"
        );
        assert_eq!(facts.pr, Some(12));
        assert_eq!(
            facts.pr_repo.map(|r| r.to_string()).as_deref(),
            Some("acme/app"),
            "with the repository it was found in"
        );
        assert!(asks.is_empty());

        // A failure keeps what was known.
        let failed = Answer::Pr {
            repo: repo_dir,
            branch: "eng-42-fix-login".into(),
            found: Err("GitHub couldn't be reached".into()),
        };
        assert!(!names.answer(failed, now));
        assert_eq!(names.facts(&dir, now).0.pr, Some(12));
    }

    #[test]
    fn an_issue_branch_asks_for_the_issue_s_title_and_shows_its_number() {
        let scratch = Scratch::new("issue");
        let dir = scratch.0.join("app");
        repo(&dir);
        git_scratch(&dir, &["checkout", "-q", "-b", "issue/12-fix-login"]);
        git_scratch(
            &dir,
            &["remote", "add", "origin", "https://github.com/acme/app.git"],
        );
        let (mut on, now) = names(Switches::default());
        let (facts, asks) = on.facts(&dir, now);
        let issue = Ticket::parse("acme/app#12");
        assert_eq!(facts.ticket, None, "not before GitHub confirms it");
        assert_eq!(
            asks[0],
            Ask::Title {
                id: "acme/app#12".into()
            }
        );
        let title = Answer::Title {
            id: "acme/app#12".into(),
            found: Ok(Some("Fix the login".into())),
        };
        assert!(on.answer(title, now));
        let facts = on.facts(&dir, now).0;
        assert_eq!(facts.label, "#12: Fix the login");
        assert_eq!(facts.ticket, issue);

        // A project's ID before a ticket's names the ticket, as it always did.
        git_scratch(&dir, &["checkout", "-q", "-b", "p-abc-4-eng-7-fix"]);
        let asks = on.facts(&dir, now + FACTS_FOUND).1;
        assert!(
            asks.contains(&Ask::Title { id: "ENG-7".into() }),
            "{asks:?}"
        );
        git_scratch(&dir, &["checkout", "-q", "issue/12-fix-login"]);

        // With GitHub off, no issue and nothing asked of it.
        let (mut off, now) = names(Switches {
            github: false,
            tickets: tickets::Set::of(|s| s != Source::GITHUB),
            ..Switches::default()
        });
        let (facts, asks) = off.facts(&dir, now);
        assert_eq!(facts.ticket, None);
        assert_eq!(facts.label, "app:issue/12-fix-login");
        assert!(asks.is_empty());
    }

    #[test]
    fn an_issue_branch_is_named_for_its_issue_and_follows_its_title() {
        let scratch = Scratch::new("issue");
        let dir = scratch.0.join("app");
        repo(&dir);
        let branch = "issue/12-eng-4-make-it-blue";
        git_scratch(&dir, &["checkout", "-q", "-b", branch]);
        let key = format!("branch.{branch}.wtnIssue");
        git_scratch(&dir, &["config", &key, "acme/app#12"]);
        let (mut names, now) = names(Switches::default());

        // Its title asked for under its reference, and no Linear ticket for
        // what only looks like one.
        let (facts, asks) = names.facts(&dir, now);
        assert_eq!(facts.label, "app:issue/12-eng-4-make-it-blue");
        assert_eq!(
            asks[0],
            Ask::Title {
                id: "acme/app#12".into()
            }
        );
        assert!(!asks.contains(&Ask::Title { id: "ENG-4".into() }));

        let title = |t: &str| Answer::Title {
            id: "acme/app#12".into(),
            found: Ok(Some(t.into())),
        };
        assert!(names.answer(title("FEAT: Make it blue"), now));
        assert_eq!(names.facts(&dir, now).0.label, "#12: Make it blue");

        // Asked again within minutes, not a day, and renamed when it changed.
        let soon = now + ISSUE_TITLE_FOUND + Duration::from_secs(1);
        let asks = names.facts(&dir, soon + FACTS_FOUND).1;
        assert!(asks.contains(&Ask::Title {
            id: "acme/app#12".into()
        }));
        assert!(names.answer(title("BUG: Make it green"), soon));
        assert_eq!(names.facts(&dir, soon).0.label, "#12: Make it green");

        // With GitHub off, no issue is asked about.
        let (mut off, now) = names_with_github_off();
        let asks = off.facts(&dir, now).1;
        assert!(
            asks.iter()
                .all(|a| !matches!(a, Ask::Title { id } if id.contains('#')))
        );
    }

    fn names_with_github_off() -> (Names, Instant) {
        names(Switches {
            github: false,
            tickets: tickets::Set::of(|s| s != Source::GITHUB),
            ..Switches::default()
        })
    }

    #[test]
    fn a_wtpr_directory_shows_its_number_at_once_and_asks_its_repository_only_in_a_fork_s_clone() {
        let scratch = Scratch::new("wtpr");
        let dir = scratch.0.join("pr-41-feature");
        repo(&dir);
        git_scratch(&dir, &["checkout", "-q", "-b", "feature"]);
        let remote = |name: &str, url: &str| git_scratch(&dir, &["remote", "add", name, url]);
        remote("origin", "https://github.com/me/app.git");

        // A clone with no upstream: its origin's number at once, its PR asked
        // for by that number for its title.
        let (mut plain, now) = names(Switches::default());
        let (facts, asks) = plain.facts(&dir, now);
        assert_eq!((facts.pr, facts.pr_repo), (Some(41), None));
        assert_eq!(facts.label, "pr-41-feature:feature");
        let repo_dir = dir.join(".git");
        assert_eq!(
            asks,
            vec![Ask::Pr {
                dir: dir.clone(),
                repo: repo_dir.clone(),
                branch: "feature".into(),
                by_number: true,
            }]
        );
        let pr = Answer::Pr {
            repo: repo_dir.clone(),
            branch: "feature".into(),
            found: titled(41, "me/app", "Retry failed fetches"),
        };
        assert!(plain.answer(pr, now));
        let facts = plain.facts(&dir, now).0;
        assert_eq!((facts.pr, facts.pr_repo), (Some(41), None));
        assert_eq!(facts.label, "Retry failed fetches");
        assert_eq!(facts.pr_title.as_deref(), Some("Retry failed fetches"));

        // A fork's clone: the number at once, its repository asked.
        remote("upstream", "https://github.com/acme/app.git");
        let (mut names, now) = names(Switches::default());
        let (facts, asks) = names.facts(&dir, now);
        assert_eq!((facts.pr, facts.pr_repo), (Some(41), None));
        assert_eq!(
            asks,
            vec![Ask::Pr {
                dir: dir.clone(),
                repo: repo_dir.clone(),
                branch: "feature".into(),
                by_number: false,
            }]
        );
        let pr = Answer::Pr {
            repo: repo_dir,
            branch: "feature".into(),
            found: found(41, "acme/app"),
        };
        assert!(names.answer(pr, now));
        let facts = names.facts(&dir, now).0;
        assert_eq!(facts.pr, Some(41));
        assert_eq!(
            facts.pr_repo.map(|r| r.to_string()).as_deref(),
            Some("acme/app")
        );
    }

    #[test]
    fn the_answer_holds_while_the_branch_does() {
        let scratch = Scratch::new("hold");
        let dir = scratch.0.join("app");
        repo(&dir);
        let (mut names, now) = names(Switches::default());
        assert_eq!(names.facts(&dir, now).0.label, "app");
        git_scratch(&dir, &["checkout", "-q", "-b", "feature"]);
        // A new branch is worked out again at once.
        assert_eq!(names.facts(&dir, now).0.label, "app:feature");
    }

    #[test]
    fn with_lookups_off_nothing_is_asked() {
        let scratch = Scratch::new("off");
        let dir = scratch.0.join("app");
        repo(&dir);
        git_scratch(&dir, &["checkout", "-q", "-b", "eng-42-fix"]);
        for switches in [
            Switches {
                github: false,
                tickets: tickets::Set::default(),
                ..Switches::default()
            },
            Switches {
                lookups: false,
                ..Switches::default()
            },
        ] {
            let (mut names, now) = names(switches);
            let (facts, asks) = names.facts(&dir, now);
            assert!(asks.is_empty(), "{switches:?}");
            assert_eq!(facts.label, "app:eng-42-fix");
            assert_eq!(facts.pr, None);
        }
        // Only GitHub off: the title is still asked for, the PR not.
        let (mut names, now) = names(Switches {
            github: false,
            tickets: tickets::Set::of(|s| s != Source::GITHUB),
            ..Switches::default()
        });
        assert_eq!(
            names.facts(&dir, now).1,
            vec![Ask::Title {
                id: "ENG-42".into()
            }]
        );
    }

    #[test]
    fn a_wtpr_directory_has_its_number_without_waiting_for_its_lookup() {
        let scratch = Scratch::new("wtpr-number");
        let dir = scratch.0.join("pr-77-fix");
        repo(&dir);
        git_scratch(&dir, &["checkout", "-q", "-b", "someone-fix"]);
        let (mut names, now) = names(Switches::default());
        let (facts, asks) = names.facts(&dir, now);
        assert_eq!((facts.pr, facts.pr_repo), (Some(77), None));
        assert_eq!(facts.label, "pr-77-fix:someone-fix");
        assert!(matches!(
            &asks[..],
            [Ask::Pr {
                by_number: true,
                ..
            }]
        ));
        // Another PR's answer under the branch never names the tab.
        let other = Answer::Pr {
            repo: dir.join(".git"),
            branch: "someone-fix".into(),
            found: titled(78, "me/app", "Not this one"),
        };
        assert!(names.answer(other, now));
        let facts = names.facts(&dir, now).0;
        assert_eq!((facts.pr, facts.pr_title), (Some(77), None));
        assert_eq!(facts.label, "pr-77-fix:someone-fix");
    }

    #[test]
    fn a_branch_with_a_pr_and_no_ticket_is_named_by_the_pr_s_title_once_known() {
        let scratch = Scratch::new("pr-title");
        let dir = scratch.0.join("app");
        repo(&dir);
        git_scratch(&dir, &["checkout", "-q", "-b", "retry-failed-fetches"]);
        let (mut names, now) = names(Switches::default());
        let repo_dir = dir.join(".git");
        assert_eq!(names.facts(&dir, now).0.label, "app:retry-failed-fetches");
        // A failure before anything is known keeps the branch.
        let failed = Answer::Pr {
            repo: repo_dir.clone(),
            branch: "retry-failed-fetches".into(),
            found: Err("GitHub couldn't be reached".into()),
        };
        assert!(!names.answer(failed, now));
        assert_eq!(names.facts(&dir, now).0.label, "app:retry-failed-fetches");
        let pr = Answer::Pr {
            repo: repo_dir.clone(),
            branch: "retry-failed-fetches".into(),
            found: titled(12345, "acme/app", "Retry failed fetches"),
        };
        assert!(names.answer(pr, now));
        let facts = names.facts(&dir, now).0;
        assert_eq!(facts.pr, Some(12345));
        assert_eq!(facts.label, "Retry failed fetches");
        assert_eq!(
            label::label(None, &facts.label, facts.pr),
            "#12345 Retry failed fetches"
        );
        // A PR kept by a build before that kept its title: the branch.
        let untitled = Answer::Pr {
            repo: repo_dir,
            branch: "retry-failed-fetches".into(),
            found: found(12345, "acme/app"),
        };
        assert!(names.answer(untitled, now));
        assert_eq!(names.facts(&dir, now).0.label, "app:retry-failed-fetches");
    }

    #[test]
    fn a_branch_that_only_looks_like_a_ticket_takes_the_pr_s_title() {
        let scratch = Scratch::new("pr-lookalike");
        let dir = scratch.0.join("app");
        repo(&dir);
        git_scratch(&dir, &["checkout", "-q", "-b", "patch-1"]);
        let (mut names, now) = names(Switches::default());
        names.answer(
            Answer::Pr {
                repo: dir.join(".git"),
                branch: "patch-1".into(),
                found: titled(12345, "acme/app", "Fix a typo"),
            },
            now,
        );
        // Before Linear answers, while it fails, and once it has no such
        // ticket alike.
        assert_eq!(names.facts(&dir, now).0.label, "Fix a typo");
        names.answer(
            Answer::Title {
                id: "PATCH-1".into(),
                found: Err("Linear couldn't be reached".into()),
            },
            now,
        );
        assert_eq!(names.facts(&dir, now).0.label, "Fix a typo");
        // A real ticket's form wins once Linear confirms it.
        names.answer(
            Answer::Title {
                id: "PATCH-1".into(),
                found: Ok(Some("Patch the build".into())),
            },
            now,
        );
        assert_eq!(names.facts(&dir, now).0.label, "PATCH-1: Patch the build");
    }

    #[test]
    fn a_pr_on_an_issue_s_branch_is_named_by_the_issue() {
        let scratch = Scratch::new("pr-issue");
        let dir = scratch.0.join("app");
        repo(&dir);
        git_scratch(&dir, &["checkout", "-q", "-b", "issue/12-fix-login"]);
        git_scratch(
            &dir,
            &["remote", "add", "origin", "https://github.com/acme/app.git"],
        );
        let (mut names, now) = names(Switches::default());
        names.answer(
            Answer::Pr {
                repo: dir.join(".git"),
                branch: "issue/12-fix-login".into(),
                found: titled(12345, "acme/app", "Log in again after a timeout"),
            },
            now,
        );
        assert_eq!(
            names.facts(&dir, now).0.label,
            "app:issue/12-fix-login",
            "the branch until the issue's title is known, never the PR's"
        );
        // Still the branch while the issue's lookup fails.
        names.answer(
            Answer::Title {
                id: "acme/app#12".into(),
                found: Err("GitHub couldn't be reached".into()),
            },
            now,
        );
        assert_eq!(names.facts(&dir, now).0.label, "app:issue/12-fix-login");
        names.answer(
            Answer::Title {
                id: "acme/app#12".into(),
                found: Ok(Some("FEAT: Fix the login".into())),
            },
            now,
        );
        let facts = names.facts(&dir, now).0;
        assert_eq!(
            label::label(None, &facts.label, facts.pr),
            "#12345 #12: Fix the login"
        );
    }

    #[test]
    fn a_lookup_not_answered_is_asked_again_once_lost() {
        let now = Instant::now();
        let mut known = Known {
            value: None::<u64>,
            next: now,
            asked: None,
        };
        assert!(known.due(now));
        assert!(!known.due(now + Duration::from_secs(60)));
        assert!(known.due(now + LOST));
        // Answered with nothing: asked again a minute later.
        assert!(!take(&mut known, Ok(None), now, PR_FOUND, PR_MISSING));
        assert!(!known.due(now + Duration::from_secs(30)));
        assert!(known.due(now + PR_MISSING));
    }
}

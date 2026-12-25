//! What the sidebar and mission control know from GitHub and Linear, looked
//! up in the background, as the sidebar daemon's lookups did
//! (lib/sidebar/daemon.js's `polled` and `guarded`, and the files each one
//! came from):
//!
//! - `schedule`: when each lookup is due: every 15 seconds with the
//!   `poll_fast` setting on, else at its slow interval, never twice at once,
//!   paused while you're away and all asked again on your return, and asked
//!   again soon when something appends to the `github` file in the state
//!   directory.
//! - `repo`: the GitHub repository a tab's directory belongs to, and in a
//!   fork's clone the project its `upstream` remote names, read from git's
//!   config file rather than by running git.
//! - `prs`: every tab's pull request, in one GraphQL query, into
//!   `Sources::facts` (lib/sidebar/prs.js).
//! - `landing`: what lands in each repository a tab is in, and each tab's
//!   place in it: Switchboard's merge queue and GitHub's; mission
//!   control's Landing view.
//! - `prboard`, `ciboard`, `queues`, `tickets`, `inbox`: mission control's
//!   PRs and CI views, the merge queues the Landing view shows, and the
//!   Tickets and Inbox views, as `ViewData`.
//! - `setup`: what a view says when GitHub or Linear isn't set up
//!   (lib/sidebar/setup-help.js).
//! - `serve`: the server's side: starting the lookups on its tick, taking
//!   their answers, and what mission control reads (`Sources::view`).
//!
//! Every lookup runs in a task of its own and answers with
//! its part's event; the server keeps only what the last answer said, so a
//! draw never waits on the network, and a failed look keeps what was known
//! with its error above it.

pub mod ciboard;
pub mod inbox;
pub mod landing;
pub mod prboard;
pub mod prnotices;
pub mod prs;
pub mod queues;
pub mod repo;
pub mod schedule;
pub mod serve;
pub mod setup;
pub mod tickets;

use crate::settings::Key;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::facts::PrFacts;
use crate::integrations::github::Repo;
use crate::items::{Item, ViewData};
use crate::mux::{PaneId, TabId};
use crate::settings;

pub use repo::PrKey;
pub use serve::Answer;

/// The views this part gives mission control, by the name `Sources::view`
/// takes.
pub const PRS: &str = "prs";
pub const CI: &str = "ci";
/// What is landing: each repository's landing queue and merge queue (the
/// Merge queues view before).
pub const LANDING: &str = "landing";
pub const TICKETS: &str = "tickets";
pub const INBOX: &str = "inbox";
pub const VIEWS: [&str; 5] = [PRS, CI, LANDING, TICKETS, INBOX];

/// What a lookup knows of a tab, taken from the server when it is asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabInfo {
    pub id: TabId,
    /// Its number (`@tab_number`), as the views say "tab 3".
    pub index: usize,
    /// Its label, as the tab bar shows it.
    pub name: String,
    /// Its label with the directory's name in place of a PR's title
    /// (`@tab_label_without_pr_title`), which what finds a ticket's tab
    /// reads, a PR's title being someone's words.
    pub ticket_name: String,
    /// The directory it is named from.
    pub path: Option<PathBuf>,
    /// Its branch's PR, from the tab names' lookup.
    pub pr: Option<u64>,
    /// The repository that PR is in, where the lookup found it; `None` when
    /// only its number is known (a `wtpr` directory's), its origin's then.
    pub pr_in: Option<Repo>,
    /// The GitHub repository its directory belongs to: its origin's.
    pub repo: Option<Repo>,
    /// In a fork's clone, the project its `upstream` remote names, where
    /// its PRs may be.
    pub upstream: Option<Repo>,
    /// What its PR is asked for by, when it leads to one: the first GitHub
    /// has an answer for is its PR (origin's before upstream's).
    pub keys: Vec<PrKey>,
    /// Every PR it follows (`tabs::prs`) whose repository is known, its
    /// current one's among them, each asked about with the rest.
    pub listed: Vec<PrKey>,
    /// Where it works, for the landing queue: its directory, then its panes'
    /// (Notes, which M-e may have put beside it and focused, left out).
    pub dirs: Vec<PathBuf>,
    /// Its panes and the Claude sessions running in them, which place it in
    /// the landing queue by the pane or session that took the lock.
    pub panes: Vec<PaneId>,
    pub sessions: Vec<String>,
}

impl TabInfo {
    /// The repository its PR is in: where the lookup found it, else its
    /// origin.
    pub fn pr_repo(&self) -> Option<&Repo> {
        self.pr_in.as_ref().or(self.repo.as_ref())
    }
}

impl Default for TabInfo {
    fn default() -> TabInfo {
        TabInfo {
            id: TabId(0),
            index: 0,
            name: String::new(),
            ticket_name: String::new(),
            path: None,
            pr: None,
            pr_in: None,
            repo: None,
            upstream: None,
            keys: Vec::new(),
            listed: Vec::new(),
            dirs: Vec::new(),
            panes: Vec::new(),
            sessions: Vec::new(),
        }
    }
}

/// What the sources keep on the server.
#[derive(Default)]
pub struct Sources {
    /// What GitHub and the landing queue say of each tab (src/facts.rs),
    /// worked out from the lookups, read by the sidebar.
    pub facts: crate::facts::Facts,
    schedule: schedule::Schedule,
    /// What GitHub last said of each PR the tabs lead to.
    known: HashMap<PrKey, PrFacts>,
    /// When it last said so of each, by the PR's address, in milliseconds:
    /// an answer may leave one out, whose facts stay as old as they were.
    known_at: HashMap<String, i64>,
    /// The keys asked about at least once, so a tab's new PR is asked about
    /// at once rather than on the next round.
    asked: HashSet<PrKey>,
    /// The worktrees no tab is in, by their path, with what their PR is
    /// asked for by (their branch, in origin and a fork's upstream), so the
    /// Work map knows which merged (the daemon's `untabbed` stand-ins for
    /// tabs).
    untabbed: HashMap<PathBuf, Vec<PrKey>>,
    /// Each repository the tabs are in, with what lands there.
    pub(crate) landing: landing::Read,
    board: prboard::Board,
    queues: queues::Queues,
    /// Your PRs' checks, which the CI view lists.
    checks: Vec<Item>,
    /// Your PRs' checks past the CI search's first page, as last read.
    ci_kept: ciboard::Kept,
    /// What the PR board's last answer said of each PR, and your PRs' news
    /// found from it, kept until dismissed (`prnotices`).
    pr_known: prnotices::Known,
    pr_notices: Vec<Item>,
    views: BTreeMap<&'static str, ViewData>,
    /// When a view was last asked for by going to it, for asking at most so
    /// often (the daemon's `cameTo`).
    came: HashMap<&'static str, std::time::Instant>,
    kept: serve::Kept,
}

/// What the lookups last said, handed over in an upgrade.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Handed {
    views: BTreeMap<String, ViewData>,
    known: Vec<(PrKey, PrFacts)>,
    known_at: HashMap<String, i64>,
    tickets: Option<Vec<Value>>,
    queues: queues::Queues,
}

impl Sources {
    /// The views whose lookups have waited on their answer for over
    /// `after`, by their labels (`Schedule::stuck`), for the health light.
    pub fn stuck(&self, now: std::time::Instant, after: std::time::Duration) -> Vec<&'static str> {
        self.schedule.stuck(now, after)
    }

    /// What GitHub said of these PRs, read now.
    fn learn(&mut self, found: Vec<(PrKey, PrFacts)>, now: i64) {
        self.known_at
            .extend(found.iter().map(|(_, f)| (f.url.clone(), now)));
        self.known.extend(found);
    }

    /// What the lookups last said, for the build after an upgrade.
    pub(crate) fn handed(&self) -> Handed {
        let views = self.views.iter();
        let known = self.known.iter();
        Handed {
            views: views.map(|(n, v)| (n.to_string(), v.clone())).collect(),
            known: known.map(|(k, f)| (k.clone(), f.clone())).collect(),
            known_at: self.known_at.clone(),
            tickets: self.kept.issues().cloned(),
            queues: self.queues.clone(),
        }
    }

    /// Takes it up, so a lookup that fails in this build keeps what the one
    /// before it said.
    pub(crate) fn take_up(&mut self, mut handed: Handed) {
        for name in VIEWS {
            if let Some(view) = handed.views.remove(name) {
                self.views.insert(name, view);
            }
        }
        let checks = self.views.get(CI);
        self.checks = checks.map(|v| v.items.clone()).unwrap_or_default();
        self.known = handed.known.into_iter().collect();
        self.known_at = handed.known_at;
        self.kept.take_issues(handed.tickets);
        self.queues = handed.queues;
    }

    /// Whether what is known has yet to be put to the tabs and what lands
    /// read, as their first tick does.
    pub(crate) fn is_unread(&self) -> bool {
        !self.kept.has_read_all() || (self.facts.is_empty() && !self.known.is_empty())
    }

    /// When the lookups last answered for a PR, in milliseconds, by its
    /// address; `None` when they haven't since the server started. The
    /// phone and the core protocol's frontends ask.
    pub(crate) fn pr_read_at(&self, url: &str) -> Option<i64> {
        self.known_at.get(url).copied()
    }

    /// A directory's origin as `owner/name`, as the lookups last read it,
    /// with no read of its own, so the drawing path may ask
    /// (`source_tabs` keeps it fresh).
    pub(crate) fn origin_kept(&self, dir: &std::path::Path) -> Option<String> {
        self.kept.origin_kept(dir).map(ToString::to_string)
    }

    /// The repositories a directory's PRs are looked for in (origin's,
    /// then upstream's in a fork's clone), `owner/name` each, as the
    /// lookups last read them; `None` before they have.
    /// A directory's origin, `owner/name` on GitHub, as the lookups last
    /// read it; `None` before they have or outside GitHub.
    pub(crate) fn origin_of(&self, dir: &std::path::Path) -> Option<Repo> {
        self.kept.origin_kept(dir).cloned()
    }

    pub(crate) fn repos_kept(&self, dir: &std::path::Path) -> Option<Vec<String>> {
        self.kept
            .remotes_kept(dir)
            .map(|r| r.all().map(ToString::to_string).collect())
    }

    /// A view's data, or `None` while its settings keep it out of mission
    /// control (the service off, or the view): `PRS`, `CI`, `TICKETS` or
    /// `INBOX`; `LANDING`'s is only how its merge queues were last asked,
    /// the view itself put together on the server (`Server::landing_view`).
    /// Before its first answer it is an empty `ViewData` with no `at`, for a
    /// view to say it is still looking.
    pub fn view(&self, name: &str) -> Option<&ViewData> {
        if !enabled(name) {
            return None;
        }
        static EMPTY: ViewData = ViewData {
            items: Vec::new(),
            setup: None,
            error: None,
            empty: None,
            columns: Vec::new(),
            footer: Vec::new(),
            head: serde_json::Value::Null,
            at: None,
            answered_at: None,
        };
        Some(self.views.get(name).unwrap_or(&EMPTY))
    }

    /// What GitHub last said of the PR of a worktree no tab is in, by its
    /// branch; none with the github setting off.
    pub fn untabbed_pr(&self, path: &std::path::Path) -> Option<&PrFacts> {
        if !settings::is_on(Key::GITHUB) {
            return None;
        }
        self.untabbed
            .get(path)?
            .iter()
            .find_map(|key| self.known.get(key))
    }

    /// The newest commit naming each of the Inbox's tickets, as the last
    /// look found them.
    pub fn inbox_links(&self) -> &std::collections::HashMap<String, inbox::Commit> {
        &self.kept.inbox_links
    }

    /// Takes a notification off the Inbox at once, once its menu has marked
    /// it read in Linear (`inbox::mark_read`).
    pub fn drop_inbox_item(&mut self, notification: &str) {
        if let Some(view) = self.views.get_mut(INBOX) {
            view.items.retain(|i| i.id != notification);
        }
    }
}

/// Whether a view is on: its service's setting and its own. The Landing
/// view needs no service, since its landing queues are files; its merge
/// queues are asked of GitHub only with the github setting on too.
pub fn enabled(name: &str) -> bool {
    let (service, own) = match name {
        PRS => (Key::GITHUB, Key::PR_BOARD),
        CI => (Key::GITHUB, Key::VIEW_CI),
        LANDING => return settings::is_on(Key::VIEW_LANDING),
        TICKETS => (Key::LINEAR, Key::TICKET_BOARD),
        INBOX => (Key::LINEAR, Key::VIEW_INBOX),
        _ => return false,
    };
    settings::is_on(service) && settings::is_on(own)
}

/// Whether a tab is in the Build failing group: its open PR has a failing
/// check and is in no merge queue, with the `build_failing` setting on, as
/// model.js's `buildFailing` had it.
pub fn build_failing(pr: Option<&PrFacts>) -> bool {
    pr.is_some_and(|pr| {
        pr.state == crate::facts::PrState::Open
            && pr.merge.is_none()
            && pr.checks.is_some_and(|c| c.fail > 0)
    }) && settings::is_on(Key::BUILD_FAILING)
}

/// The repositories your PRs from the tabs may be in, each once, in the
/// order first met: each tab's origin, and in a fork's clone the project its
/// upstream names. What the PR board and the CI view search.
pub(crate) fn pr_repos_of(tabs: &[TabInfo]) -> Vec<String> {
    let mut seen: Vec<String> = Vec::new();
    for repo in tabs.iter().flat_map(|t| t.repo.iter().chain(&t.upstream)) {
        let name = repo.to_string();
        if !seen.iter().any(|s| s.eq_ignore_ascii_case(&name)) {
            seen.push(name);
        }
    }
    seen
}

/// The repositories the tabs are in (their origins), each once, in the
/// order first met: whose merge queues the Landing view shows.
pub(crate) fn repos_of(tabs: &[TabInfo]) -> Vec<String> {
    let mut seen = Vec::new();
    for tab in tabs {
        if let Some(repo) = &tab.repo {
            let name = repo.to_string();
            if !seen.contains(&name) {
                seen.push(name);
            }
        }
    }
    seen
}

/// An item's time from GitHub's or Linear's ISO timestamp.
pub(crate) fn ms_of(iso: Option<&str>) -> Option<i64> {
    iso?.parse::<jiff::Timestamp>()
        .ok()
        .map(|t| t.as_millisecond())
}

/// A JSON value's text at a path, or "".
pub(crate) fn text<'a>(v: &'a serde_json::Value, pointer: &str) -> &'a str {
    v.pointer(pointer)
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
}

/// Items with their columns' order kept: the board views give their items
/// column by column, each with its column as `group`.
pub(crate) fn in_columns(columns: &[&str], items: Vec<Item>) -> Vec<Item> {
    let mut out = Vec::with_capacity(items.len());
    for column in columns {
        out.extend(
            items
                .iter()
                .filter(|i| i.group.as_deref() == Some(column))
                .cloned(),
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::integrations::github::parse_name_with_owner;

    #[test]
    fn what_the_lookups_said_is_taken_up_by_a_new_build() {
        let mut was = Sources::default();
        let item = Item {
            id: "ABC-8".into(),
            ..Item::default()
        };
        let view = ViewData {
            items: vec![item],
            at: Some(5),
            ..ViewData::default()
        };
        was.views.insert(CI, view.clone());
        was.views.insert(TICKETS, view);
        was.kept
            .take_issues(Some(vec![serde_json::json!({ "identifier": "ABC-8" })]));
        was.known_at.insert("https://example.com/41".into(), 7);
        let queue = queues::Queue {
            url: "https://example.com/queue".into(),
            entries: vec![serde_json::json!({ "position": 1 })],
        };
        was.queues.by_repo.insert("acme/notes".into(), queue);
        let text = serde_json::to_string(&was.handed()).unwrap();
        let mut is = Sources::default();
        is.take_up(serde_json::from_str(&text).unwrap());
        assert_eq!(is.handed(), was.handed());
        assert_eq!(is.checks.len(), 1);
        assert_eq!(is.queues, was.queues);
        assert!(is.is_unread());
    }

    #[test]
    fn an_answer_leaving_a_pr_out_leaves_its_facts_as_old_as_they_were() {
        let found = |number: u64| {
            let url = format!("https://github.com/acme/api/pull/{number}");
            let key = PrKey::Number {
                repo: parse_name_with_owner("acme/api").unwrap(),
                number,
            };
            let pr = serde_json::json!({ "number": number, "state": "OPEN", "url": url });
            let facts = prs::facts_from(&pr, &key).unwrap();
            (key, facts)
        };
        let mut sources = Sources::default();
        sources.learn(vec![found(41), found(42)], 1_000);
        sources.learn(vec![found(42)], 2_000);
        let at = |n| sources.pr_read_at(&format!("https://github.com/acme/api/pull/{n}"));
        assert_eq!((at(41), at(42), at(43)), (Some(1_000), Some(2_000), None));
    }

    #[test]
    fn the_pr_views_search_each_origin_and_a_fork_s_upstream_once() {
        let tab = |origin: &str, upstream: Option<&str>| TabInfo {
            repo: parse_name_with_owner(origin),
            upstream: upstream.and_then(parse_name_with_owner),
            ..TabInfo::default()
        };
        let tabs = vec![
            tab("me/widgets", Some("acme/widgets")),
            tab("acme/api", None),
            tab("Me/Widgets", Some("acme/widgets")),
        ];
        assert_eq!(
            pr_repos_of(&tabs),
            ["me/widgets", "acme/widgets", "acme/api"]
        );
        // The merge queues stay each tab's origin's.
        assert!(!repos_of(&tabs).contains(&"acme/widgets".to_string()));
    }
}

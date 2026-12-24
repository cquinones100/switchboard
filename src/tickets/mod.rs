//! Where a repository's tickets come from, behind one interface: every part
//! that reads a ticket (`wt`, M-W, M-i and M-l, the tab's ticket and name,
//! the Tickets view's menu, `/shape`'s label, autopilot) asks it here
//! rather than naming a service itself.
//!
//! A source is a `Provider`, one of the services repos.json's `tickets` can
//! name, held as a `Source` (`Kept`, which adds a note's checklist, `notes`,
//! kept apart since its items have no ID, state or link to read), and a
//! ticket is a `Ticket`, the service that keeps it given by
//! `Ticket::source`. What differs by source is a method of `Provider`, and
//! the source's own module (`github`, `linear`) implements it: recognizing
//! a ticket in text, a branch or a tab's name, listing the tickets you'd
//! choose a tab's from, the words each part says of it, and how `wt` and
//! M-W start work from one. Reading the service itself goes through
//! `integrations`, behind each source's setting (`Provider::key`, the same
//! word as repos.json's `tickets`), so the request audit and
//! `integrations::run_by_you` apply as they always did.
//!
//! A new source is a module here implementing `Provider`, its entry in
//! `SOURCES`, a setting of its key in `assets/settings.json`, its service
//! under `integrations`, and, for tickets of a new shape, a `Ticket`
//! variant with its arms in this module; no part outside it matches on a
//! source.

pub mod github;
pub mod linear;
pub mod notes;

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::process::ExitCode;

use crate::integrations::github::Repo;
use crate::items::Item;
use crate::mux::part::Ctx;
use crate::mux::server::ClientId;
use crate::worktree::Given;

/// Every source, in the order they are looked through for a branch's or a
/// name's ticket: a new source is its module and its line here.
const SOURCES: &[Source] = &[Source::GITHUB, Source::LINEAR];

/// What a ticket source does, each of its words and ways that differ from
/// another's.
pub trait Provider: Sync {
    /// Its key: what repos.json's `tickets` says for it, and its setting's
    /// name.
    fn key(&self) -> &'static str;

    /// The setting that turns it on and off.
    fn setting(&self) -> crate::settings::Key;

    /// How it is named to you.
    fn name(&self) -> &'static str;

    /// Its place among the sources `wt` and M-W offer where the
    /// repository's `tickets` isn't set, the lowest first.
    fn offered_rank(&self) -> u8;

    /// What `wt` and M-W's question of where to start work from call it.
    fn offered_words(&self) -> &'static str;

    /// Whether work can start from its tickets in the repository at
    /// `root`. Files alone.
    fn offered_at(&self, _root: &Path) -> bool {
        true
    }

    /// How Settings' Tickets row offers it.
    fn kept_label(&self) -> &'static str;

    /// What Settings' Tickets row says of a repository that keeps its work
    /// there.
    fn kept_words(&self) -> &'static str;

    /// "Shape a new ticket…" naming it.
    fn shape_label(&self) -> &'static str;

    /// The Shape a new ticket box's title, naming it.
    fn shape_title(&self) -> &'static str;

    /// What choosing a tab's ticket from its tickets says.
    fn choosing(&self) -> Choosing;

    /// The tickets the branch checked out in `dir` was started for, from
    /// git's own files, `branch` its name, in the order they count.
    fn of_branch(&self, dir: &Path, common_dir: &Path, branch: &str) -> Vec<Ticket>;

    /// The ticket a tab is titled after, from the branch checked out in
    /// `dir`: a branch that only looks like a ticket is harmless, the
    /// source having no such ticket.
    fn titled_by_branch(&self, dir: &Path, common_dir: &Path, branch: &str) -> Option<Ticket>;

    /// Whether a new tab in `dir` can be named after its ticket, as the
    /// box that names it offers.
    fn names_tab_at(&self, dir: &Path) -> bool;

    /// The ticket the branch checked out in `dir` was started for, when
    /// the branch names the tab after it with nothing asked of the
    /// service, as the box that names a tab takes it.
    fn names_itself(&self, _dir: &Path) -> Option<Ticket> {
        None
    }

    /// The ticket a branch's name alone gives, as a tab names it short, for
    /// the drawing path, which reads no file.
    fn short_in_branch(&self, branch: &str) -> Option<String>;

    /// The ticket a branch's name leads with, as a worktree's row names it.
    fn leading_in_branch(&self, branch: &str) -> Option<String>;

    /// The ticket of its kind a name gives (a tab's label, "Shaping
    /// ABC-123: ..."), when its tickets are named by an ID a name can hold.
    fn in_name(&self, _name: &str) -> Option<Ticket> {
        None
    }

    /// What M-i and "Choose this tab's ticket or project…" say each time
    /// in a repository whose tickets it keeps while it is off, when they
    /// say more than its tip.
    fn off_said(&self) -> Option<&'static str> {
        None
    }

    /// What the ticket view says finding none of its tickets in a branch.
    fn none_in_branch_words(&self) -> &'static str;

    /// The tickets to choose a tab's from, for the repository at `dir`.
    /// Asks the service, so off the server's task.
    fn yours<'a>(
        &'a self,
        dir: Option<&'a Path>,
    ) -> Pin<Box<dyn Future<Output = Result<Lists, String>> + Send + 'a>>;

    /// Where the Tickets view's menu opens its tickets, while it is on:
    /// the option's label and its link, from the view's `items` and the
    /// front pane's repository on GitHub.
    fn tickets_link(&self, items: &[Item], repo: Option<&str>) -> Option<(String, String)>;

    /// Whether autopilot takes its tickets that carry the repository's
    /// issue label (repos.json's `issueLabel`), which Settings then lists.
    fn autopilot_by_label(&self) -> bool {
        false
    }

    /// M-W's next question in `repo`, for one of its tickets.
    fn ask_work(
        &self,
        this: &mut crate::work::serve::StartWork,
        ctx: &mut dyn Ctx,
        client: ClientId,
        repo: PathBuf,
    );

    /// `wt` alone in the repository at `root`: one of its tickets picked,
    /// and its work started.
    fn wt_pick(
        &self,
        given: &Given,
        root: &Path,
        trusted: bool,
        made: &mut bool,
    ) -> Result<ExitCode, String>;

    /// `wt <n>` in a repository that keeps its work here, `name` the
    /// repository as said.
    fn wt_number(
        &self,
        given: &Given,
        name: &str,
        n: u64,
        trusted: bool,
        made: &mut bool,
    ) -> Result<ExitCode, String>;
}

/// A service a repository's tickets can be kept in, one of `SOURCES`.
#[derive(Clone, Copy)]
pub struct Source(&'static dyn Provider);

impl Source {
    pub const GITHUB: Source = Source(&github::GitHub);
    pub const LINEAR: Source = Source(&linear::Linear);

    /// Every source, in `SOURCES`' order.
    pub fn all() -> impl Iterator<Item = Source> {
        SOURCES.iter().copied()
    }

    /// The order `wt` and M-W offer them in, where the repository's
    /// `tickets` isn't set.
    pub fn offered() -> Vec<Source> {
        let mut all: Vec<Source> = Source::all().collect();
        all.sort_by_key(|s| s.offered_rank());
        all
    }

    /// `key`'s inverse.
    pub fn parse(key: &str) -> Option<Source> {
        Source::all().find(|s| s.key() == key)
    }

    /// Whether its setting is on.
    pub fn is_on(self) -> bool {
        crate::settings::is_on(self.setting())
    }

    /// Its place in `SOURCES`.
    fn index(self) -> usize {
        SOURCES.iter().position(|s| *s == self).unwrap_or(0)
    }
}

impl std::ops::Deref for Source {
    type Target = dyn Provider;

    fn deref(&self) -> &(dyn Provider + 'static) {
        self.0
    }
}

impl PartialEq for Source {
    fn eq(&self, other: &Source) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Source {}

impl std::hash::Hash for Source {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

impl std::fmt::Debug for Source {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.key())
    }
}

/// Some of the sources, such as those whose setting is on, held where the
/// settings are read once (the tabs' names, the Tickets view's menu).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Set(u32);

impl Set {
    /// The sources `on` takes.
    pub fn of(on: impl Fn(Source) -> bool) -> Set {
        Set(Source::all()
            .filter(|s| on(*s))
            .fold(0, |bits, s| bits | 1 << s.index()))
    }

    /// Every source.
    pub fn all() -> Set {
        Set::of(|_| true)
    }

    pub fn has(self, source: Source) -> bool {
        self.0 & 1 << source.index() != 0
    }
}

/// Where a repository's work is kept, its `tickets` in repos.json: one of
/// the sources, or a note's checklist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kept {
    In(Source),
    Notes,
}

impl Kept {
    /// Every value `tickets` takes: each source, then a note's checklist.
    pub fn all() -> impl Iterator<Item = Kept> {
        Source::all()
            .map(Kept::In)
            .chain(std::iter::once(Kept::Notes))
    }

    /// As repos.json writes it.
    pub fn key(self) -> &'static str {
        match self {
            Kept::In(source) => source.key(),
            Kept::Notes => "notes",
        }
    }

    /// `key`'s inverse.
    pub fn parse(key: &str) -> Option<Kept> {
        Kept::all().find(|k| k.key() == key)
    }

    /// How Settings' Tickets row offers it.
    pub fn label(self) -> &'static str {
        match self {
            Kept::In(source) => source.kept_label(),
            Kept::Notes => "A note's checklist, with a plan note each",
        }
    }

    /// What Settings' Tickets row says of a repository that keeps its work
    /// here.
    pub fn words(kept: Option<Kept>) -> &'static str {
        match kept {
            Some(Kept::In(source)) => source.kept_words(),
            Some(Kept::Notes) => {
                "Its work is kept in a note's checklist: /shape adds an item and its plan, wt starts one, and autopilot works the note chosen in its settings"
            }
            None => {
                "Where its work is kept, GitHub issues, Linear or a note's checklist, which /shape files new work in, wt <number> starts it from, M-i opens a branch's ticket from and autopilot takes it from; not set, each of them refuses"
            }
        }
    }

    /// Whether autopilot takes its tickets carrying the repository's issue
    /// label.
    pub fn by_label(kept: Option<Kept>) -> bool {
        kept.and_then(Kept::source)
            .is_some_and(|s| s.autopilot_by_label())
    }

    /// The service it names, `None` for a note's checklist.
    pub fn source(self) -> Option<Source> {
        match self {
            Kept::In(source) => Some(source),
            Kept::Notes => None,
        }
    }

    /// The Shape a new ticket box's title, naming where it is filed.
    pub fn shape_title(kept: Option<Kept>) -> &'static str {
        match kept {
            Some(Kept::In(source)) => source.shape_title(),
            Some(Kept::Notes) => "Shape a new note item",
            None => "Shape a new ticket",
        }
    }

    /// "Shape a new ticket…" naming where it is filed.
    pub fn shape_label(kept: Option<Kept>) -> &'static str {
        match kept {
            Some(Kept::In(source)) => source.shape_label(),
            Some(Kept::Notes) => "Shape a new ticket as a note's item…",
            None => "Shape a new ticket…",
        }
    }
}

/// Where the work of the repository at `dir` is kept (`repos::tickets_at`).
/// Runs git, so off the server's task.
pub fn kept_at(dir: &Path) -> Result<Option<Kept>, String> {
    Ok(crate::repos::tickets_at(dir)?.and_then(|k| Kept::parse(&k)))
}

/// Where a repository's entry in repos.json says its work is kept.
pub fn kept_of(entry: &serde_json::Map<String, serde_json::Value>) -> Option<Kept> {
    crate::repos::tickets_of(entry).and_then(|k| Kept::parse(&k))
}

/// `kept_at` from the files alone (`repos::tickets_known`), for the
/// server's task.
pub fn kept_known(dir: &Path) -> Option<Kept> {
    crate::repos::tickets_known(dir).and_then(|k| Kept::parse(&k))
}

/// What a tab's work is on, by the service that keeps it: a Linear ticket,
/// a Linear project, or one of the repository's GitHub issues.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ticket {
    Linear(String),
    /// A project, by what Linear's `project(id:)` takes: its `P-<TEAM>-<n>`
    /// identifier, or its slug.
    Project(String),
    Issue {
        repo: Repo,
        number: u64,
    },
}

impl Ticket {
    /// What `switchboard ticket-view` and `@tab_ticket` take:
    /// `ENG-42`, `project:P-ENG-4`, `owner/repo#12`.
    pub fn arg(&self) -> String {
        match self {
            Ticket::Linear(id) => id.clone(),
            Ticket::Project(id) => format!("project:{id}"),
            Ticket::Issue { repo, number } => format!("{repo}#{number}"),
        }
    }

    /// `arg`'s inverse; a bare `P-<TEAM>-<n>` is a project too.
    pub fn parse(text: &str) -> Option<Ticket> {
        Ticket::parse_any(text).filter(Ticket::plain)
    }

    /// Whether an issue's repository is names alone, never `.` or `..`,
    /// which would reach past its cache folder or GitHub path.
    fn plain(&self) -> bool {
        match self {
            Ticket::Issue { repo, .. } => [&repo.owner, &repo.name]
                .iter()
                .all(|part| !part.is_empty() && part.chars().any(|c| c != '.')),
            _ => true,
        }
    }

    fn parse_any(text: &str) -> Option<Ticket> {
        let text = text.trim();
        linear::project_arg(text)
            .or_else(|| github::issue_arg(text))
            .or_else(|| linear::id_of(text).map(Ticket::Linear))
    }

    /// How it is named to you: `ENG-42`, `P-ENG-4`, `owner/repo#12`.
    pub fn shown(&self) -> String {
        match self {
            Ticket::Project(id) => id.clone(),
            other => other.arg(),
        }
    }

    /// How a tab names it, short, in its label and boxes: `ENG-42`,
    /// `P-ENG-4`, an issue by its number, `#12`, its repository being the
    /// tab's own.
    pub fn short(&self) -> String {
        match self {
            Ticket::Issue { number, .. } => format!("#{number}"),
            other => other.shown(),
        }
    }

    /// The service that keeps it.
    pub fn source(&self) -> Source {
        match self {
            Ticket::Issue { .. } => Source::GITHUB,
            Ticket::Linear(_) | Ticket::Project(_) => Source::LINEAR,
        }
    }

    /// Linear ticket's ID, `None` for any other ticket.
    pub fn linear_id(self) -> Option<String> {
        match self {
            Ticket::Linear(id) => Some(id),
            _ => None,
        }
    }

    /// The number the tab's label names it by, `#12 <title>`: an issue's.
    pub fn number(&self) -> Option<u64> {
        match self {
            Ticket::Issue { number, .. } => Some(*number),
            _ => None,
        }
    }

    /// Whether its view gets the pictures its text links to: not an issue's
    /// or a project's, whose words may be anyone's, so an image in them would
    /// tell its author's server when they are read.
    pub fn fetches_pictures(&self) -> bool {
        matches!(self, Ticket::Linear(_))
    }

    /// Whether a tab started for it keeps its directory's name until its
    /// title is known, never taking the PR's: an issue's, which is known
    /// to be one, while a Linear ID read from a branch may be none.
    pub fn named_before_its_title(&self) -> bool {
        matches!(self, Ticket::Issue { .. })
    }

    /// It as read from `copy`, the copy its view last read or a lookup
    /// holds (a Linear ticket's fields, a project's, or a GitHub issue's).
    pub fn read(&self, copy: Option<&serde_json::Value>) -> Read {
        let text = |k: &str| {
            copy.and_then(|c| c.get(k))
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
        };
        match self {
            Ticket::Issue { number, .. } => Read {
                heading: format!("Issue #{number}"),
                state: copy.and_then(github::state_of),
                body: text("body"),
                url: text("html_url").or_else(|| self.url()),
            },
            // A project's copy is the project view's: its name and status.
            Ticket::Project(_) => Read {
                heading: self.shown(),
                state: copy.and_then(|c| {
                    linear::state_of(&serde_json::json!({ "state": c.get("status") }))
                }),
                body: text("content").or_else(|| text("description")),
                url: text("url"),
            },
            Ticket::Linear(_) => Read {
                heading: self.shown(),
                state: copy.and_then(linear::state_of),
                body: text("description"),
                url: text("url"),
            },
        }
    }

    /// Its view, `switchboard ticket-view` run on this terminal.
    pub fn view(self) -> ExitCode {
        match self {
            Ticket::Issue { repo, number } => crate::views::issue::main(repo, number),
            Ticket::Project(id) => crate::views::project::main(id),
            Ticket::Linear(id) => crate::views::ticket::main(Some(id)),
        }
    }

    /// Its link, when it is known without asking: an issue's.
    pub fn url(&self) -> Option<String> {
        match self {
            Ticket::Issue { repo, number } => {
                Some(format!("https://github.com/{repo}/issues/{number}"))
            }
            _ => None,
        }
    }

    /// Whether M-p's "Copy the branch's ticket ID" copies it: a ticket,
    /// never a project.
    pub fn copied(&self) -> bool {
        !matches!(self, Ticket::Project(_))
    }

    /// The copy of it its view last read, from the cache.
    pub fn last_read(&self) -> Option<serde_json::Value> {
        crate::util::read_json(self.cache_file())
    }

    /// The file its view keeps the copy it last read in.
    pub fn cache_file(&self) -> PathBuf {
        match self {
            Ticket::Issue { repo, number } => crate::views::issue::cache_file(repo, *number),
            Ticket::Linear(id) => crate::views::ticket::cache_file(id),
            Ticket::Project(id) => crate::views::project::cache_file(id),
        }
    }

    /// It read from its source, through the read its view makes (M-i), or
    /// why it couldn't be.
    pub async fn fetch(&self) -> Result<serde_json::Value, String> {
        match self {
            Ticket::Issue { repo, number } => crate::views::issue::fetch(repo, *number).await,
            Ticket::Linear(id) => crate::views::ticket::fetch(id).await,
            Ticket::Project(id) => crate::views::project::fetch(id).await,
        }
    }

    /// Its link to open, when it is known without asking: an issue's, or a
    /// Linear ticket's at the workspace written down.
    pub fn link_now(&self) -> Option<String> {
        match self {
            Ticket::Linear(id) => linear::link_now(id),
            _ => self.url(),
        }
    }

    /// Its link, asked of its source where it isn't known without asking;
    /// `None` when the source has none for it.
    pub async fn link(&self, source: &str) -> Result<Option<String>, String> {
        if let Some(url) = self.link_now() {
            return Ok(Some(url));
        }
        match self {
            Ticket::Linear(id) => linear::ticket_url(id, source).await,
            Ticket::Project(id) => crate::views::project::url(id).await,
            Ticket::Issue { .. } => Ok(None),
        }
    }

    /// What is said when its source has no link for it.
    pub fn no_link_words(&self) -> String {
        match self {
            Ticket::Linear(id) => format!("Linear has no ticket {id}."),
            other => format!(
                "{} has no link for {}.",
                other.source().name(),
                other.shown()
            ),
        }
    }
}

/// The ticket a directory's branch is for, from git's own files, by the
/// repository's ticket source (repos.json's `tickets`): its GitHub issue
/// with `github`, its Linear ticket with `linear`, and none with `notes`
/// or none set, since nothing guesses where a repository keeps its work.
pub fn of_dir(dir: &Path, kept: Option<Kept>) -> Option<Ticket> {
    first_on(of_dir_all(dir, kept))
}

/// Every ticket `of_dir` chooses from, in its order.
pub fn of_dir_all(dir: &Path, kept: Option<Kept>) -> Vec<Ticket> {
    match kept.and_then(Kept::source) {
        Some(source) => of_branch_by(dir, source),
        None => Vec::new(),
    }
}

/// The tickets of `source` the branch checked out in `dir` was started for.
pub fn of_branch_by(dir: &Path, source: Source) -> Vec<Ticket> {
    match crate::tabs::git::locate(dir).filter(|p| p.on_branch()) {
        Some(place) => source.of_branch(dir, &place.common_dir, &place.branch),
        None => Vec::new(),
    }
}

/// The ticket of `source`'s a tab is titled after, from the branch checked
/// out in `dir`, `branch` its name, whatever the repository's `tickets`
/// says: a branch that only looks like a ticket is harmless, the source
/// having no such ticket. Projects name no tab.
pub fn titled_by_branch(
    dir: &Path,
    common_dir: &Path,
    branch: &str,
    source: Source,
) -> Option<Ticket> {
    source.titled_by_branch(dir, common_dir, branch)
}

/// What a reader of a tab's ticket in `dir` says finding none: that the
/// repository's ticket source isn't set (`repos::unset_words`) when it is
/// a repository with none set, else `otherwise`. Reads files alone.
pub fn none_words(dir: &Path, otherwise: &str) -> String {
    match crate::sources::repo::origin_of(dir) {
        Some(repo) if kept_known(dir).is_none() => crate::repos::unset_words(&repo.to_string()),
        _ => otherwise.to_string(),
    }
}

/// The source whose tickets M-i's picker offers, by where the repository
/// keeps its work: its own source, else Linear's tickets and projects.
pub fn picks_from(kept: Option<Kept>) -> Source {
    kept.and_then(Kept::source).unwrap_or(Source::LINEAR)
}

/// What the ticket view says finding no ticket for a branch of a
/// repository that keeps its work where `kept` says.
pub fn none_in_branch_words(kept: Option<Kept>) -> &'static str {
    match kept {
        Some(Kept::In(source)) => source.none_in_branch_words(),
        Some(Kept::Notes) => "No ticket: this repository keeps its work in a note's checklist.",
        // Before there were other sources, a branch's ticket was Linear's.
        None => Source::LINEAR.none_in_branch_words(),
    }
}

/// The first of `found` whose source is on in Settings, else the first,
/// so one of a source turned off gives way to the next and is said to be
/// off only when nothing else is found.
pub fn first_on(found: Vec<Ticket>) -> Option<Ticket> {
    let on = found.iter().position(|t| t.source().is_on());
    let mut found = found;
    match on {
        Some(at) => Some(found.swap_remove(at)),
        None => found.into_iter().next(),
    }
}

/// The ticket a name you gave a tab names, whatever the repository's
/// source, since you named it: the first any source finds.
pub fn in_name(name: &str) -> Option<Ticket> {
    Source::all().find_map(|s| s.in_name(name))
}

/// A ticket as its copy reads: what to head it with, its state, its text
/// and its link.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Read {
    pub heading: String,
    pub state: Option<(String, Standing)>,
    pub body: Option<String>,
    pub url: Option<String>,
}

/// Where a ticket stands, whatever its source calls it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Standing {
    Open,
    Working,
    Done,
    Dropped,
}

/// The words of choosing a tab's ticket from a source's.
#[derive(Clone, Copy, Debug)]
pub struct Choosing {
    /// Said while they are read.
    pub getting: &'static str,
    /// Said when there are none.
    pub none: &'static str,
    /// The list, in "Couldn't get …".
    pub list: &'static str,
    /// One of them, in the picker's title.
    pub one: &'static str,
}

/// A ticket of yours, for the picker that chooses a tab's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Yours {
    pub ticket: Ticket,
    /// Its ID, title and state, as the picker lists it.
    pub row: String,
    created: String,
}

/// What the picker lists, and what of it the source couldn't give.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lists {
    pub found: Vec<Yours>,
    /// A line for each list not read, or read only in part.
    pub missing: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ticket_reads_back_from_what_it_is_written_as() {
        let issue = Ticket::Issue {
            repo: Repo {
                owner: "acme".into(),
                name: "widgets".into(),
            },
            number: 12,
        };
        for t in [
            Ticket::Linear("ENG-4".into()),
            Ticket::Project("P-ENG-4".into()),
            Ticket::Project("1f2e-uuid".into()),
            issue.clone(),
        ] {
            assert_eq!(Ticket::parse(&t.arg()), Some(t));
        }
        assert_eq!(
            Ticket::parse("p-eng-4"),
            Some(Ticket::Project("P-ENG-4".into()))
        );
        assert_eq!(issue.source().key(), "github");
        assert_eq!(
            issue.url().as_deref(),
            Some("https://github.com/acme/widgets/issues/12")
        );
    }

    #[test]
    fn each_source_and_where_work_is_kept_read_back_from_their_keys() {
        for source in Source::all() {
            assert_eq!(Source::parse(source.key()), Some(source));
        }
        for kept in Kept::all() {
            assert_eq!(Kept::parse(kept.key()), Some(kept));
        }
        assert_eq!(Kept::parse("jira"), None);
    }

    /// A checkout made of git's files alone, on `branch`, its config `config`.
    fn checkout(branch: &str, config: &str) -> crate::tabs::git::tests::Scratch {
        let dir =
            crate::tabs::git::tests::Scratch::new(&format!("ticket-{}", branch.replace('/', "-")));
        let git = dir.0.join(".git");
        let head = git.join("refs/heads").join(branch);
        std::fs::create_dir_all(head.parent().unwrap()).unwrap();
        std::fs::write(&head, "0123456789012345678901234567890123456789\n").unwrap();
        std::fs::write(git.join("HEAD"), format!("ref: refs/heads/{branch}\n")).unwrap();
        std::fs::write(git.join("config"), config).unwrap();
        dir
    }

    #[test]
    fn a_branch_s_ticket_is_its_issue_or_its_linear_ticket_as_the_provider_says() {
        let github = Some(Kept::In(Source::GITHUB));
        let linear = Some(Kept::In(Source::LINEAR));
        let origin = "[remote \"origin\"]\n\turl = git@github.com:acme/widgets.git\n";
        let dir = checkout("issue/12-eng-7-fix", origin);
        let issue = Ticket::Issue {
            repo: Repo {
                owner: "acme".into(),
                name: "widgets".into(),
            },
            number: 12,
        };
        assert_eq!(of_dir(&dir.0, github), Some(issue));
        assert_eq!(of_dir(&dir.0, None), None, "no guess while it isn't set");
        assert_eq!(of_dir(&dir.0, Some(Kept::Notes)), None);
        assert_eq!(of_dir(&dir.0, linear), Some(Ticket::Linear("ENG-7".into())));

        // The issue its config names, whatever the branch is called.
        let named = format!("{origin}[branch \"fix-it\"]\n\twtnIssue = acme/other#40\n");
        let dir = checkout("fix-it", &named);
        assert_eq!(
            of_dir(&dir.0, github),
            Some(Ticket::Issue {
                repo: Repo {
                    owner: "acme".into(),
                    name: "other".into(),
                },
                number: 40,
            })
        );
        let dir = checkout("eng-9-thing", origin);
        assert_eq!(of_dir(&dir.0, github), None);
        assert_eq!(of_dir(&dir.0, None), None);
        assert_eq!(of_dir(&dir.0, linear), Some(Ticket::Linear("ENG-9".into())));
    }
}

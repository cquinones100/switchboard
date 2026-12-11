//! Landed worktrees swept on the server (src/worktree_sweep): a repository
//! swept when a tab in one of its worktrees closes, and each repository a
//! tab has been in once every `RESTING`, after fetching its default branch
//! (only while Settings' GitHub is on), and, while you're at the computer,
//! GitHub asked whether each worktree's branch merged as a PR with its
//! `HEAD` (`super::merged`), what it answers kept for every later sweep,
//! the one a tab's close runs among them. The sweep runs off the server's
//! task, since it runs git, in three steps (fetch, find, remove): the
//! server hands the find the directories its panes have open, removes what
//! it found one worktree at a time, each checked against the panes again
//! just before, since one may have been opened meanwhile, and says what
//! went once the last is done. No Claude is started. Settings'
//! `sweep_landed_worktrees` off, nothing is swept, and Reopen's menu still
//! removes a worktree by hand.
//!
//! The review checkouts of someone else's PRs (`reviews`) are swept apart,
//! under Settings' `sweep_pr_reviews`: every `RESTING` (the first a minute
//! after the server starts) and when a tab in one closes, never while
//! you're away, in two steps (find, with GitHub asked about each PR while
//! Settings' GitHub is on, then remove one at a time, each checked against
//! the panes again just before), saying what went once the last is done.

use crate::settings::Key;
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime};

use super::reviews::{self, Checkout};
use super::{Ask, RESTING};
use crate::integrations::github;
use crate::mux::part::{Ctx, Part};
use crate::mux::server::Event;
use crate::{paths, settings, trust};

/// The setting that turns the sweep on.
pub const SETTING: crate::settings::Key = crate::settings::Key::SWEEP_LANDED_WORKTREES;

/// Whether this server sweeps: the setting on, and not a `switchboard try`'s
/// server (`SWITCHBOARD_CHECKOUT` set in its environment), which knows none
/// of the real workspace's tabs, whatever an older try home's settings
/// say.
fn sweeps() -> bool {
    settings::is_on(SETTING) && !in_a_try()
}

/// Whether this server offers to remove a worktree as its tab closes,
/// by the same rule (src/ui/close_offer.rs).
pub fn offers() -> bool {
    settings::is_on(crate::settings::Key::CLOSE_TAB_OFFERS_WORKTREE_REMOVAL) && !in_a_try()
}

/// Whether this server asks GitHub about the worktrees' merged PRs: while
/// either the sweep or the close offer uses the answers.
fn looks() -> bool {
    sweeps() || offers()
}

/// Whether this server sweeps review checkouts, by the same rule.
fn sweeps_reviews() -> bool {
    settings::is_on(reviews::SETTING) && !in_a_try()
}

fn in_a_try() -> bool {
    std::env::var("SWITCHBOARD_CHECKOUT").is_ok_and(|c| !c.is_empty())
}

/// How often the tabs' repositories are looked at again.
const LOOK_EVERY: Duration = Duration::from_secs(60);

/// What the sweep keeps on the server: the main clones tabs have been in
/// since it started, when each was last swept with a fetch, the sweeps
/// running, and when the tabs' repositories were last looked at.
#[derive(Debug, Default)]
pub struct Sweep {
    repos: HashSet<PathBuf>,
    swept: HashMap<PathBuf, Instant>,
    running: HashSet<PathBuf>,
    looked: Option<Instant>,
    /// When the review checkouts are next swept, and whether a sweep of
    /// them runs.
    reviews_due: Option<Instant>,
    reviewing: bool,
}

/// What the work off the task answers.
pub enum SweepEvent {
    /// The tabs' directories' main clones, found.
    Repos(Vec<PathBuf>),
    /// A repository's default branch fetched.
    Fetched(PathBuf),
    /// A repository's landed worktrees found.
    Found { main: PathBuf, trees: Vec<PathBuf> },
    /// One worktree removed (or kept, when git refused): those still to
    /// remove, and those removed so far.
    Removed {
        main: PathBuf,
        left: Vec<PathBuf>,
        removed: Vec<PathBuf>,
    },
    /// The review checkouts to remove, found.
    Reviews(Vec<Checkout>),
    /// One review checkout removed (or kept): those still to remove, and
    /// those removed so far with the bytes each freed.
    ReviewRemoved {
        left: Vec<Checkout>,
        removed: Vec<(Checkout, u64)>,
    },
}

impl Part for Sweep {
    fn name(&self) -> &'static str {
        "worktree sweep"
    }

    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        self.tick(ctx);
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<SweepEvent>() {
            self.event(ctx, *event);
        }
    }
}

impl Sweep {
    /// On every tick: once a minute, the main clones of the tabs'
    /// directories found; each not swept for `RESTING` swept, after a fetch.
    fn tick(&mut self, ctx: &mut dyn Ctx) {
        self.reviews_tick(ctx);
        if !looks() {
            return;
        }
        if self.looked.is_none_or(|at| at.elapsed() >= LOOK_EVERY) {
            self.looked = Some(Instant::now());
            let dirs: Vec<PathBuf> = ctx
                .sessions()
                .iter()
                .flat_map(|s| s.tabs.clone())
                .filter_map(|t| ctx.tab_path(t).map(PathBuf::from))
                .collect();
            let tx = ctx.queue();
            tokio::task::spawn_blocking(move || {
                let mut repos: Vec<PathBuf> = dirs
                    .iter()
                    .filter_map(|d| super::main_clone_of(d))
                    .collect();
                repos.sort();
                repos.dedup();
                let _ = tx.send(Event::to::<Sweep>(SweepEvent::Repos(repos)));
            });
        }
        let due: Vec<PathBuf> = self
            .repos
            .iter()
            .filter(|r| self.swept.get(*r).is_none_or(|at| at.elapsed() >= RESTING))
            .cloned()
            .collect();
        // One a sweep still runs in (a tab's close's) waits for the next
        // tick rather than being counted swept.
        for main in due {
            if self.start(ctx, main.clone(), settings::is_on(Key::GITHUB)) {
                self.swept.insert(main, Instant::now());
            }
        }
    }

    /// A tab closed in `dir`: its repository swept, with no fetch.
    pub fn after_close(&mut self, ctx: &mut dyn Ctx, dir: Option<PathBuf>) {
        if let Some(closed) = dir.as_deref().filter(|d| trust::in_review_dir(d))
            && sweeps_reviews()
            && !ctx.away()
        {
            self.reviews_start(ctx, Some(closed.to_path_buf()));
        }
        if !sweeps() {
            return;
        }
        let Some(main) = dir.as_deref().and_then(super::main_clone_of) else {
            return;
        };
        self.repos.insert(main.clone());
        self.start(ctx, main, false);
    }

    /// A repository swept off the task, unless a sweep of it still runs:
    /// the default branch fetched first when `fetch`. Whether it started.
    fn start(&mut self, ctx: &mut dyn Ctx, main: PathBuf, fetch: bool) -> bool {
        if !self.running.insert(main.clone()) {
            return false;
        }
        if !fetch {
            self.find(ctx, main);
            return true;
        }
        let ask_github = !ctx.away();
        let tx = ctx.queue();
        tokio::task::spawn_blocking(move || {
            super::fetch(&main);
            if ask_github && looks() {
                super::merged::look(&main, &super::listed(&main));
            }
            let _ = tx.send(Event::to::<Sweep>(SweepEvent::Fetched(main)));
        });
        true
    }

    /// The directories the panes have open: where its Claude says it works,
    /// where the program in front runs (a Claude whose Bash tool moved
    /// elsewhere still runs where it started), where the pane's own shell
    /// is under it, and its tab's `@tab_dir`.
    pub(crate) fn open(ctx: &dyn Ctx) -> Vec<PathBuf> {
        ctx.panes()
            .iter()
            .flat_map(|(p, slot)| {
                [
                    ctx.pane_dir_as_said(*p),
                    ctx.pane_own_dir_as_said(*p),
                    slot.pane.cwd(),
                    slot.pane.pid().and_then(crate::mux::procinfo::cwd_of),
                ]
            })
            .flatten()
            .collect()
    }

    /// The repository's landed worktrees found off the task.
    fn find(&mut self, ctx: &mut dyn Ctx, main: PathBuf) {
        let ask = Ask {
            main: main.clone(),
            open: Self::open(ctx),
            github: settings::is_on(Key::GITHUB),
        };
        let tx = ctx.queue();
        tokio::task::spawn_blocking(move || {
            let trees = super::find(&ask);
            let _ = tx.send(Event::to::<Sweep>(SweepEvent::Found { main, trees }));
        });
    }

    fn event(&mut self, ctx: &mut dyn Ctx, event: SweepEvent) {
        match event {
            SweepEvent::Reviews(due) => self.reviews_next(ctx, due, Vec::new()),
            SweepEvent::ReviewRemoved { left, removed } => self.reviews_next(ctx, left, removed),
            SweepEvent::Repos(repos) => self.repos.extend(repos),
            // Turned off meanwhile, or only looking for the close offer:
            // nothing is removed.
            SweepEvent::Fetched(main) | SweepEvent::Found { main, .. } if !sweeps() => {
                self.running.remove(&main);
            }
            SweepEvent::Fetched(main) => self.find(ctx, main),
            SweepEvent::Found { main, trees } => self.next(ctx, main, trees, Vec::new()),
            SweepEvent::Removed {
                main,
                left,
                removed,
            } => self.next(ctx, main, left, removed),
        }
    }

    /// The next worktree found removed off the task, one at a time, each
    /// checked again just before, against the panes as they are and every
    /// rule of `landed_worktrees`, since one may have been opened, changed
    /// and closed while git looked or removed another; once none is
    /// left (or the setting was turned off), what went is said.
    fn next(
        &mut self,
        ctx: &mut dyn Ctx,
        main: PathBuf,
        mut left: Vec<PathBuf>,
        removed: Vec<PathBuf>,
    ) {
        let open = Self::open(ctx);
        left.retain(|t| !super::is_open(t, &open));
        if left.is_empty() || !sweeps() {
            self.running.remove(&main);
            if removed.is_empty() {
                return;
            }
            ctx.say(None, &super::words(&removed));
            ctx.mission_worktrees_removed();
            return;
        }
        let tree = left.remove(0);
        let ask = Ask {
            main: main.clone(),
            open,
            github: settings::is_on(Key::GITHUB),
        };
        let tx = ctx.queue();
        tokio::task::spawn_blocking(move || {
            let mut removed = removed;
            if super::still_landed(&ask, &tree) {
                removed.extend(super::remove(&main, std::slice::from_ref(&tree)));
            }
            let _ = tx.send(Event::to::<Sweep>(SweepEvent::Removed {
                main,
                left,
                removed,
            }));
        });
    }

    /// On every tick: the review checkouts swept when due.
    fn reviews_tick(&mut self, ctx: &mut dyn Ctx) {
        if !sweeps_reviews() || ctx.away() {
            return;
        }
        let due = *self
            .reviews_due
            .get_or_insert_with(|| Instant::now() + LOOK_EVERY);
        if Instant::now() < due {
            return;
        }
        self.reviews_due = Some(Instant::now() + RESTING);
        self.reviews_start(ctx, None);
    }

    /// The review checkouts to remove found off the task, unless a sweep of
    /// them still runs: the ones the panes have open (and `closed`, the one
    /// a tab just closed in) stamped as seen, then each PR asked about
    /// while Settings' GitHub is on.
    fn reviews_start(&mut self, ctx: &mut dyn Ctx, closed: Option<PathBuf>) {
        if self.reviewing {
            return;
        }
        self.reviewing = true;
        let open = Self::open(ctx);
        let ask_github = settings::is_on(Key::GITHUB);
        let tx = ctx.queue();
        tokio::task::spawn_blocking(move || {
            let found = reviews::checkouts(&trust::review_dir());
            let mut seen_now = open.clone();
            seen_now.extend(closed);
            let record = paths::state_dir().join(reviews::RECORD);
            let seen = reviews::stamp(&record, &found, &seen_now, SystemTime::now());
            let handle = tokio::runtime::Handle::current();
            let mut repos: HashMap<PathBuf, Option<github::Repo>> = HashMap::new();
            let mut state = |c: &Checkout| {
                if !ask_github {
                    return None;
                }
                let repo = repos
                    .entry(c.main.clone())
                    .or_insert_with(|| handle.block_on(github::repo_of(&c.main)).ok())
                    .clone()?;
                // A checkout of another repository's PR than the clone's.
                if trust::review_folder(&repo.owner, &repo.name) != c.folder {
                    return None;
                }
                handle
                    .block_on(github::pr_by_number(&repo, c.number, "sweep"))
                    .ok()
                    .flatten()
                    .map(|pr| pr.state)
            };
            let due = reviews::due(&found, &open, &seen, SystemTime::now(), &mut state);
            let _ = tx.send(Event::to::<Sweep>(SweepEvent::Reviews(due)));
        });
    }

    /// The next review checkout removed off the task, one at a time, each
    /// checked again just before against the panes as they are; once none
    /// is left (or the setting was turned off), what went is said.
    fn reviews_next(
        &mut self,
        ctx: &mut dyn Ctx,
        mut left: Vec<Checkout>,
        mut removed: Vec<(Checkout, u64)>,
    ) {
        if left.is_empty() || !sweeps_reviews() {
            self.reviewing = false;
            if removed.is_empty() {
                return;
            }
            ctx.say(None, &reviews::words(&removed));
            ctx.mission_worktrees_removed();
            return;
        }
        let checkout = left.remove(0);
        let open = Self::open(ctx);
        let tx = ctx.queue();
        tokio::task::spawn_blocking(move || {
            if !reviews::kept(&checkout, &open)
                && let Some(bytes) = reviews::remove(&checkout)
            {
                removed.push((checkout, bytes));
            }
            let _ = tx.send(Event::to::<Sweep>(SweepEvent::ReviewRemoved {
                left,
                removed,
            }));
        });
    }
}

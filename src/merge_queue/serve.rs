//! The merge queue on the server: on the tick, each repository whose queue
//! (as the landing read last found it, src/sources/landing.rs) holds a PR or
//! a train is stepped (`train::step`) at most every minute (`poll`), one step at a
//! time for each, off the server's task, since a step runs git and asks
//! GitHub. What a step tells a PR's tab shows as its pane's phase, which the
//! sidebar and the Landing view show and `/queue-and-clean`'s watch reads
//! through `land-lock pr-status`. A PR is queued only in a repository whose
//! way is Switchboard's merge queue (repos.json's `lands`), and stays
//! queued when that way changes, finishing the old way. With Settings'
//! `github` off, or in a `switchboard try`'s server, which knows none of
//! the real workspace's tabs, nothing is stepped and what is queued waits;
//! with the setting off, `land-lock pr-status` says the queue is held for
//! it (`merge_queue::stopped`), so a watch ends saying why.
//!
//! A repository landing by this queue whose repos.json entry names its full
//! tests (`fullTests`) has them watched too (`watch::step`), each `WATCH`th poll, and every
//! poll while a failed run's second try or a break waits. The watch goes
//! before the train's step, in the same task, so a break holds the queue at
//! once. A break is said once, in the workspace and through `notify`. With
//! `fullTests` taken out, what was known of them goes, the hold with it.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, Instant};

use super::train::{self, Told};
use super::watch;
use crate::mux::PaneId;
use crate::mux::part::{Ctx, Part};
use crate::sources::Sources;

/// How many polls apart the full tests are looked at while nothing about
/// them waits.
const WATCH: u32 = 5;

/// How often a repository's queue is stepped, `SWITCHBOARD_MERGE_QUEUE_POLL`
/// seconds for the tests.
fn poll() -> Duration {
    std::env::var("SWITCHBOARD_MERGE_QUEUE_POLL")
        .ok()
        .and_then(|s| s.trim().parse::<f64>().ok())
        .filter(|s| s.is_finite() && *s >= 0.0)
        .map(Duration::from_secs_f64)
        .unwrap_or(Duration::from_secs(60))
}

/// Whether this server runs the queues.
fn runs() -> bool {
    let in_a_try = std::env::var("SWITCHBOARD_CHECKOUT").is_ok_and(|c| !c.is_empty());
    super::stopped().is_none() && !in_a_try
}

/// The steps under way and when each repository was last stepped.
#[derive(Debug, Default)]
pub struct MergeQueue {
    running: HashSet<PathBuf>,
    stepped: HashMap<PathBuf, Instant>,
    watched: HashMap<PathBuf, Instant>,
}

/// What is due in a repository.
struct Due {
    common: PathBuf,
    repo: String,
    branch: Option<String>,
    full_tests: Option<String>,
    /// Its queue's trains.
    queue: bool,
    /// Its default branch's full tests.
    watch: bool,
}

/// Looks at the full tests, and gives what to say of a break.
async fn look(at: &train::Repo, forge: &train::GitHub) -> anyhow::Result<Option<String>> {
    let Some(workflow) = &at.full_tests else {
        // A repos.json that can't be read now, or couldn't when the
        // repository was, says nothing of it.
        let unset = crate::repos::read().is_ok_and(|data| {
            crate::repos::watched_tests_of(&crate::repos::entry_of(&data, &forge.repo)).is_none()
        });
        if !unset {
            return Ok(None);
        }
        super::change(&at.common, |q| {
            super::full::mended(q);
            q.full = Default::default();
        })?;
        return Ok(None);
    };
    let label = at.common.parent().and_then(crate::repos::issue_label_known);
    let said = watch::step(at, workflow, label.as_deref(), forge, crate::util::now_ms()).await?;
    if said.is_some() {
        // The issue filed is autopilot's next.
        crate::autopilot::issues::forget(&crate::paths::state_dir());
    }
    Ok(said)
}

/// A step's answer: what it tells the tabs, or why it failed (kept in the
/// queue's file for the Landing view; the next step tries again).
pub enum MergeQueueEvent {
    Stepped {
        common: PathBuf,
        told: Result<Vec<Told>, String>,
        /// The step recorded a PR merged, or failed, maybe after a merge, so
        /// main may have moved.
        merged: bool,
        /// The default branch's full tests broke: said once.
        broke: Option<String>,
    },
}

impl Part for MergeQueue {
    fn name(&self) -> &'static str {
        "merge queue"
    }

    /// The merge queue's part of the tick.
    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        if !runs() || tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let since =
            |at: Option<&Instant>, every: Duration| at.is_none_or(|at| at.elapsed() >= every);
        let due: Vec<Due> = ctx
            .part::<Sources>()
            .landing
            .repos
            .iter()
            .filter(|r| !self.running.contains(&r.common))
            .filter_map(|r| {
                let full = &r.prs.full;
                let every = match full.waiting() {
                    true => poll(),
                    false => poll() * WATCH,
                };
                Some(Due {
                    common: r.common.clone(),
                    repo: r.repo.clone()?,
                    branch: r.branch.clone(),
                    full_tests: r.full_tests.clone(),
                    queue: r.prs.busy() && since(self.stepped.get(&r.common), poll()),
                    watch: (r.full_tests.is_some() || !full.is_empty())
                        && since(self.watched.get(&r.common), every),
                })
            })
            .filter(|d| d.queue || d.watch)
            .collect();
        for due in due {
            let Due {
                common,
                repo,
                branch,
                ..
            } = due;
            self.running.insert(common.clone());
            if due.queue {
                self.stepped.insert(common.clone(), Instant::now());
            }
            if due.watch {
                self.watched.insert(common.clone(), Instant::now());
            }
            let tx = ctx.to::<MergeQueue>();
            let handle = tokio::runtime::Handle::current();
            tokio::task::spawn_blocking(move || {
                let last_merge =
                    |common: &PathBuf| super::read(common).merged.iter().map(|m| m.at).max();
                let before = last_merge(&common);
                // A clone with no origin/HEAD (made with git init and a
                // remote added) asks GitHub for its default branch.
                let branch = match branch {
                    Some(branch) => Ok(branch),
                    None => match crate::integrations::github::parse_name_with_owner(&repo) {
                        Some(r) => handle
                            .block_on(crate::integrations::github::default_branch(
                                &r,
                                train::SOURCE,
                            ))
                            .map_err(|e| format!("couldn't find the default branch: {e}")),
                        None => Err(format!("{repo} isn't a GitHub repository")),
                    },
                };
                let mut broke = None;
                let told = match branch {
                    Ok(branch) => {
                        let at = train::Repo {
                            common: common.clone(),
                            branch,
                            full_tests: due.full_tests,
                        };
                        let forge = train::GitHub { repo };
                        let looked = match due.watch {
                            true => handle.block_on(look(&at, &forge)),
                            false => Ok(None),
                        };
                        // The trains go on past a look that failed, which
                        // is said once they have.
                        let looked = looked
                            .map(|said| broke = said)
                            .map_err(|e| format!("the full tests: {e:#}"));
                        let told = match due.queue {
                            true => handle
                                .block_on(train::step(&at, &forge, crate::util::now_ms()))
                                .map_err(|e| e.to_string()),
                            false => Ok(Vec::new()),
                        };
                        // A train's step has cleared what the last look
                        // said, and may have said why it failed itself.
                        let failed = looked.err();
                        if failed.is_some() || (!due.queue && super::read(&common).failed.is_some())
                        {
                            let _ = super::change(&common, |q| q.failed = failed);
                        }
                        told
                    }
                    Err(e) => Err(e),
                };
                // A step that went through keeps what it recorded itself.
                if let Err(e) = &told {
                    let _ = super::change(&common, |q| q.failed = Some(e.clone()));
                }
                // A step that failed may have merged on GitHub before it
                // failed (its fetch after the merge), recording nothing.
                let merged = told.is_err() || last_merge(&common) != before;
                tx.send(MergeQueueEvent::Stepped {
                    common,
                    told,
                    merged,
                    broke: broke.clone(),
                });
                if let Some(text) = broke
                    && let Err(e) = crate::cmd::notify::send(&text, Some("merge queue"))
                {
                    eprintln!("merge queue: couldn't notify you that {text} ({e})");
                }
            });
        }
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        let Ok(event) = event.downcast::<MergeQueueEvent>() else {
            return;
        };
        let MergeQueueEvent::Stepped {
            common,
            told,
            merged,
            broke,
        } = *event;
        self.running.remove(&common);
        if let Some(text) = broke {
            ctx.say(None, &text);
        }
        // Main moved on GitHub: counted at once, not on the hour.
        if merged {
            ctx.with(|b: &mut crate::mux::behind::Behind, ctx| b.check(ctx));
        }
        // A failed step is in the queue's file already (`failed`).
        if let Ok(told) = told {
            for t in told {
                let Some(pane) = t.pane.as_deref().and_then(|p| p.parse::<PaneId>().ok()) else {
                    continue;
                };
                let now = crate::util::now_ms();
                let agents = ctx.agents_mut();
                let _ = agents.set_option(pane, "@agent_phase", Some(&t.words), now);
                let _ = agents.set_option(pane, "@agent_loop", Some("queue"), now);
            }
        }
        ctx.redraw_everywhere();
    }
}

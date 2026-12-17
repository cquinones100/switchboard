//! Each tab as the sidebar and mission control see it, and where it goes
//! (lib/sidebar/model.js): its label and color, what its Claude is doing,
//! the work it runs in the background, its pin and reminder, and what
//! GitHub and the landing queue say of it, placed in one stage, which the
//! sidebar groups it under and mission control lists it under alike, in
//! order of what needs you most.
//!
//! The rules take the settings and the time they depend on as `Rules`, and
//! nothing here reads a file or the server, so each can be tested on tabs
//! made up for it; `serve` builds the tabs from the server's state.

use crate::settings::Key;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::path::PathBuf;

use super::claude::{LoopRun, Scheduled, SessionRef, Turn};
use super::text::{self, Badge};
use crate::facts::{Checks, Landing, PrState};
use crate::mux::{PaneId, TabId};
use crate::tabs::Rgb;
use crate::ui::kit::Mark;
use crate::ui::when::{self, Said};

/// What a tab's Claude is doing, as the sidebar tells it: the agent state's
/// waiting, done and working, and two of its own. A Claude tab whose turn
/// ended with background tasks still running (a review loop, a CI watch, a
/// shell) is `Background`: Claude carries on when they end, so it isn't
/// waiting for you. One whose turn an API error cut short is waiting, on the
/// error, until the conversation goes on.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum TabState {
    Waiting,
    Done,
    Working,
    Background,
    #[default]
    Idle,
}

impl TabState {
    /// Most in need of you first, the order agent-state.sh rolled a window's
    /// panes up by (model.js's `RANK`).
    pub fn rank(self) -> u8 {
        match self {
            TabState::Waiting => 0,
            TabState::Done => 1,
            TabState::Working | TabState::Background => 2,
            TabState::Idle => 3,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            TabState::Waiting => "waiting",
            TabState::Done => "done",
            TabState::Working => "working",
            TabState::Background => "background",
            TabState::Idle => "idle",
        }
    }

    /// Working, in the foreground or the background.
    pub fn busy(self) -> bool {
        matches!(self, TabState::Working | TabState::Background)
    }
}

/// The tab option a direct landing leaves, `<short hash> <branch> <clone
/// branch> <repo>`, the repository its main clone's git directory and the
/// clone branch what that main clone had checked out, which the direct
/// landing set before it was retired, kept on a tab from then. It counts only while the tab is in that main
/// clone on that branch (`landed_here`), so a tab gone on to other work, a
/// worktree, another repository or a new branch, however Claude started
/// there, isn't filed under Merged; a prompt given in the tab
/// (`Server::agent_hook`) or a worktree command taking the tab up
/// (`worktree::take_up_work`) takes it off.
pub const LANDED: &str = "@tab_landed";

/// A direct landing's mark read back: the short hash, the branch landed on,
/// the main clone's branch then and the repository's git directory.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LandedMark {
    pub hash: String,
    pub branch: String,
    pub clone_branch: String,
    pub repo: PathBuf,
}

/// `@tab_landed`'s value read back, the repository last since its path may
/// hold spaces.
pub fn landed_mark(value: &str) -> Option<LandedMark> {
    let mut words = value.trim().splitn(4, ' ');
    let (hash, branch, clone_branch) = (words.next()?, words.next()?, words.next()?);
    let repo = words.next()?.trim();
    let given = [hash, branch, clone_branch, repo];
    given.iter().all(|w| !w.is_empty()).then(|| LandedMark {
        hash: hash.to_string(),
        branch: branch.to_string(),
        clone_branch: clone_branch.to_string(),
        repo: PathBuf::from(repo),
    })
}

/// Whether a tab whose checkout git places (`tabs::git::locate`) is still
/// where its landing left it: the landed repository's main clone, not one
/// of its worktrees, on the branch it had then.
pub fn landed_here(mark: &LandedMark, place: &crate::tabs::git::GitPlace) -> bool {
    place.git_dir == place.common_dir
        && place.common_dir == mark.repo
        && place.branch == mark.clone_branch
}

/// Where a tab's pull request stands on its way in (prs.js's `tab.merge`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MergeState {
    Queued,
    Merged,
}

/// The loop a tab runs in the background: one of the loop skills' runs, or
/// a loop on a timer between its ticks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TabLoop {
    Run(LoopRun),
    Scheduled(Scheduled),
}

impl TabLoop {
    /// `review`, `ci`, `queue`, `deploy` or `scheduled`.
    pub fn kind(&self) -> &str {
        match self {
            TabLoop::Run(run) => run.kind,
            TabLoop::Scheduled(_) => "scheduled",
        }
    }
}

/// One of the PRs a tab follows, as the sidebar, its Tabs card and the
/// picker of its PRs show it (boards 127 to 129).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PrLine {
    pub number: u64,
    /// `owner/name`, empty when not known (its directory's origin's).
    pub repo: String,
    /// Whether it is in another repository than the tab's directory.
    pub elsewhere: bool,
    /// Its title, empty until looked up.
    pub title: String,
    pub mark: crate::ui::kit::Mark,
    /// Where it stands in a few words (`tabs::prs::standing`), and in full
    /// (`standing_long`); empty until looked up.
    pub standing: String,
    pub standing_long: String,
    pub current: bool,
}

/// What follows a pinned tab's number, dim, in the sidebar and M-j.
pub const PINNED_MARK: &str = "·";

/// One tab, with all the sidebar and mission control show of it.
#[derive(Clone, Debug)]
pub struct TabModel {
    pub id: TabId,
    /// Its number (`@tab_number`), kept while it is open, as the status
    /// line shows it.
    pub index: usize,
    /// Its number is pinned (`@tab_number_pinned`, src/tabs/pins.rs),
    /// marked with a dim `·` after it.
    pub number_pinned: bool,
    /// Its place among its session's tabs, from 1, the order the sidebar
    /// keeps them in, which their numbers needn't follow.
    pub place: usize,
    /// Its session's name.
    pub session: String,
    /// Whether a client shows its session.
    pub attached: bool,
    /// Whether it is its session's tab in front.
    pub current: bool,
    pub zoomed: bool,
    /// Its label without the PR in front (`@tab_label` after `#12 `).
    pub name: String,
    /// `name` as what finds a ticket's tab reads it: with the directory's
    /// name in place of a PR's title (`@tab_label_without_pr_title`),
    /// someone's words, never the ticket the tab is on.
    pub ticket_name: String,
    /// The name it was given, by hand or by a skill.
    pub own_name: Option<String>,
    pub pr: Option<u64>,
    /// The repository that PR is in, where its lookup found it (in a fork's
    /// clone, possibly the project upstream names); `None` when only its
    /// number is known, its directory's origin's then.
    pub pr_repo: Option<String>,
    /// Every PR it follows when there are several (`tabs::prs`), the
    /// current one first; empty with one or none.
    pub prs: Vec<PrLine>,
    /// The ticket its branch is for (`Server::tab_ticket`): its GitHub
    /// issue or Linear ticket.
    pub ticket: Option<crate::tickets::Ticket>,
    /// Its directory's GitHub repository, origin's `owner/name`, as the
    /// lookups last read it; `None` outside one or before it is read.
    pub repo: Option<String>,
    /// The repository its directory is in, by its main clone's directory
    /// (`tabs::git::main_clone`), every worktree of one sharing it.
    pub repo_dir: Option<PathBuf>,
    /// In another repository than the one the sidebar is filtered to
    /// (`Side::repo`), so under Other repos whatever it is doing; set by the
    /// filter's marking (`sidebar_marked`, and `sidebar_all_marked` for
    /// mission control's Tabs view).
    pub elsewhere: bool,
    /// Outside the repository the sidebar is filtered to with a reminder
    /// come due, so under Reminders elsewhere rather than folded away in
    /// Other repos; set by the same marking.
    pub outside_filter: bool,
    /// Such a tab's repository, by its folder's name, `None` outside one.
    pub from_repo: Option<String>,
    pub color: Option<Rgb>,
    pub state: TabState,
    /// Flagged by hand (M-f) to come back to, under Flagged until unflagged.
    pub pinned: bool,
    /// A status set by hand ("Set its status…", `@tab_status`): the stage
    /// you chose, and the one Switchboard read as you chose it, which holds
    /// only while Switchboard's own reading stays that (`by_hand`).
    pub by_hand: Option<(Stage, Stage)>,
    /// The numbers of the open tabs it waits on (`@tab_waits_on`) that
    /// aren't done yet, lowest first; empty when it waits on none.
    pub waits_on: Vec<usize>,
    /// Marked to land without asking (`@land`).
    pub land: bool,
    /// When it opened, in seconds (`@tab_opened`); none for a tab from a
    /// build before it was kept.
    pub opened: Option<i64>,
    /// A reminder set on it (`@remind_at`, seconds, and `@remind_note`).
    pub remind_at: Option<i64>,
    pub remind_note: Option<String>,
    /// What its pane finished loading while you were elsewhere ("Diff",
    /// `@tab_ready`), under Needs you until you go to it.
    pub ready: Option<String>,
    /// A routine's tab: when the routine runs next (`@routine_next`,
    /// seconds), for "routine · next 2:30 PM" while it is idle.
    pub routine_next: Option<i64>,
    /// Opened by the mode that works a note continuously (`@autopilot`).
    pub autopilot: bool,
    /// Landed and back in the main clone, closing soon (`@autopilot_left`).
    pub autopilot_landed: bool,
    /// Landed without asking (`@autopilot_autoland`, the commit pushed).
    pub autopilot_autoland: bool,
    /// The tab's Notes, opened beside its pane with M-e
    /// (src/notes/serve.rs).
    pub notes_here: bool,
    /// The title of the note Notes shows, for the Notes tab's own line
    /// (`@notes_open`, which the app sets on its pane); `None` in every
    /// other tab.
    pub notes_open: Option<String>,
    /// Background tasks running.
    pub background: usize,
    /// The Monitor watches running, by description.
    pub monitors: Vec<String>,
    /// The background shells running that aren't watches.
    pub shells: usize,
    pub tab_loop: Option<TabLoop>,
    /// The tool call in a few words, as its hooks recorded it.
    pub activity: Option<String>,
    /// What it waits on: a permission, a question, an API error.
    pub wait: Option<String>,
    /// The same word for word, when its hook said it.
    pub ask: Option<crate::agent::Wait>,
    /// The tool call its Claude is on, while it works.
    pub doing: Option<crate::agent::Doing>,
    /// How full its Claude's context is, in percent, as its statusline
    /// last told the server.
    pub context: Option<u8>,
    /// Its last turn in a sentence, as Haiku wrote it once the turn ended
    /// (src/mission/summary.rs).
    pub summary: Option<String>,
    /// The round its review loop is on, working or between rounds; 0 with
    /// none.
    pub round: usize,
    /// The review loop's round cap, as codex-review last set the tab's
    /// `@tab_review_round`; 0 when it hasn't.
    pub round_cap: usize,
    /// Whether the review loop stopped at its cap and waits on you.
    pub at_cap: bool,
    /// The loop skill its session runs, from when the skill was asked for.
    pub loop_skill: Option<String>,
    /// The loop's step, when it says (queue-and-clean's landing).
    pub phase: Option<String>,
    /// Since when it has been in its state, in seconds; for an idle tab,
    /// when it last did anything.
    pub since: Option<i64>,
    pub path: Option<PathBuf>,
    /// The program its pane runs, named for a tab with no Claude.
    pub command: Option<String>,
    pub panes: Vec<PaneId>,
    pub active: Option<PaneId>,
    /// The pane its Claude runs in, and its conversation.
    pub claude_pane: Option<PaneId>,
    pub claude: Option<SessionRef>,
    /// Its conversation's last turn, for mission control's cards and peeks.
    pub turn: Option<Turn>,
    pub merge: Option<MergeState>,
    /// Landed straight on a branch rather than through a PR, the short
    /// hash pushed and the branch (`@tab_landed`, which the direct
    /// landing set before it was retired): filed under Merged as GitHub's merged PRs are.
    pub landed_on: Option<(String, String)>,
    /// Its place in the merge queue.
    pub position: Option<u32>,
    pub pr_state: Option<PrState>,
    pub checks: Option<Checks>,
    /// APPROVED, CHANGES_REQUESTED, REVIEW_REQUIRED.
    pub review: Option<String>,
    /// Lines added and deleted.
    pub size: Option<(u64, u64)>,
    pub landing: Option<Landing>,
    /// The way it lands by while it lands, named by its chip in the
    /// Landing group and on its card (boards 193 to 196).
    pub way: Option<crate::repos::Way>,
    /// The slot of the queue for heavy work a command in its panes waits
    /// for, else holds (src/slots).
    pub slot: Option<crate::slots::TabSlot>,
}

impl TabModel {
    /// A tab with nothing known of it but its number and name, idle.
    pub fn new(id: TabId, index: usize, name: &str) -> TabModel {
        TabModel {
            id,
            index,
            number_pinned: false,
            place: index,
            session: String::new(),
            attached: false,
            current: false,
            zoomed: false,
            name: name.to_string(),
            ticket_name: name.to_string(),
            own_name: None,
            pr: None,
            pr_repo: None,
            prs: Vec::new(),
            ticket: None,
            repo: None,
            repo_dir: None,
            elsewhere: false,
            outside_filter: false,
            from_repo: None,
            color: None,
            state: TabState::Idle,
            pinned: false,
            by_hand: None,
            waits_on: Vec::new(),
            land: false,
            opened: None,
            remind_at: None,
            remind_note: None,
            ready: None,
            routine_next: None,
            autopilot: false,
            autopilot_landed: false,
            autopilot_autoland: false,
            notes_here: false,
            notes_open: None,
            background: 0,
            monitors: Vec::new(),
            shells: 0,
            tab_loop: None,
            activity: None,
            wait: None,
            ask: None,
            doing: None,
            context: None,
            summary: None,
            round: 0,
            round_cap: 0,
            at_cap: false,
            loop_skill: None,
            phase: None,
            since: None,
            path: None,
            command: None,
            panes: Vec::new(),
            active: None,
            claude_pane: None,
            claude: None,
            turn: None,
            merge: None,
            landed_on: None,
            position: None,
            pr_state: None,
            checks: None,
            review: None,
            size: None,
            landing: None,
            way: None,
            slot: None,
        }
    }
}

/// What the rules depend on that isn't the tab: the time, and the settings
/// that turn a kind of tab off (`reminders`, `build_failing`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rules {
    pub now_ms: i64,
    pub reminders: bool,
    pub build_failing: bool,
    /// Settings' `tab_waits_on`: a tab waiting on another is filed under
    /// Waiting on a tab.
    pub waits: bool,
}

impl Rules {
    /// Now, with the settings as last read.
    pub fn now() -> Rules {
        Rules {
            now_ms: crate::util::now_ms(),
            reminders: crate::settings::is_on(Key::REMINDERS),
            build_failing: crate::settings::is_on(Key::BUILD_FAILING),
            waits: crate::settings::is_on(Key::TAB_WAITS_ON),
        }
    }

    pub fn now_secs(&self) -> i64 {
        self.now_ms.div_euclid(1000)
    }
}

/// A reminder come due: it needs you until you go to the tab.
pub fn reminder_due(tab: &TabModel, r: &Rules) -> bool {
    r.reminders && tab.remind_at.is_some_and(|at| at * 1000 <= r.now_ms)
}

/// A reminder still to come: the tab waits under Reminders, with the time
/// left, while it isn't working, ahead of a failing build, since you set
/// the reminder to leave it until then.
pub fn reminder_later(tab: &TabModel, r: &Rules) -> bool {
    r.reminders && tab.remind_at.is_some_and(|at| at * 1000 > r.now_ms)
}

/// Whether a tab needs you: a reminder come due, what it loaded ready, or
/// Claude waiting on you or finished there.
pub fn needs_tab(tab: &TabModel, r: &Rules) -> bool {
    reminder_due(tab, r)
        || tab.ready.is_some()
        || matches!(tab.state, TabState::Waiting | TabState::Done)
}

/// Most in need of you first: by state, then waiting or finished longest,
/// then by place.
pub fn by_need(a: &TabModel, b: &TabModel) -> Ordering {
    a.state
        .rank()
        .cmp(&b.state.rank())
        .then_with(|| {
            if matches!(a.state, TabState::Waiting | TabState::Done) {
                a.since.unwrap_or(0).cmp(&b.since.unwrap_or(0))
            } else {
                Ordering::Equal
            }
        })
        .then(a.place.cmp(&b.place))
}

/// By the tab's number, lowest first, then its place: every stage's order
/// but Needs you's and the queue's.
fn by_number(a: &TabModel, b: &TabModel) -> Ordering {
    a.index.cmp(&b.index).then(a.place.cmp(&b.place))
}

/// In Needs you, the reminders come due first (you set them yourself),
/// then by need.
pub fn reminders_first(a: &TabModel, b: &TabModel, r: &Rules) -> Ordering {
    let first = |t: &TabModel| reminder_due(t, r);
    first(b).cmp(&first(a)).then_with(|| by_need(a, b))
}

/// A merged PR's tab still at work on it: deploy-test waiting for the deploy
/// or recording its test, or Claude working under /deploy-test or the
/// /queue-and-clean that follows it after the merge. A direct landing has
/// no deploy to test: its queue-and-clean cleaning up is under its loop's
/// stage, as any work is, until it stops, and then under Merged.
pub fn testing_deploy(tab: &TabModel) -> bool {
    tab.merge == Some(MergeState::Merged)
        && tab.landed_on.is_none()
        && (tab.tab_loop.as_ref().is_some_and(|l| l.kind() == "deploy")
            || (tab.state.busy() && matches!(tab.loop_skill.as_deref(), Some("deploy" | "queue"))))
}

/// A tab between turns whose only background work is watches (Monitor's,
/// or a shell command that only waits, `claude::WAITS`) and shells is
/// watching, not working: Claude has nothing to do until one reports or
/// ends. A background agent is work of Claude's, so it keeps the tab working.
pub fn monitoring_only(tab: &TabModel) -> bool {
    let watched = tab.monitors.len() + tab.shells;
    tab.state == TabState::Background
        && watched > 0
        && watched == tab.background
        && tab.tab_loop.is_none()
}

/// What a monitoring tab waits on: `monitoring · CI`, `waiting on 1 shell`,
/// or both.
fn monitoring_words(tab: &TabModel) -> String {
    let watches = (!tab.monitors.is_empty())
        .then(|| joined(std::iter::once("monitoring".to_string()).chain(tab.monitors.clone())));
    let n = tab.shells;
    let shells = (n > 0).then(|| format!("waiting on {n} shell{}", if n == 1 { "" } else { "s" }));
    joined(watches.into_iter().chain(shells))
}

/// An open PR, neither queued nor merged, with a check that failed.
pub fn build_failing(tab: &TabModel, r: &Rules) -> bool {
    r.build_failing
        && tab.pr_state == Some(PrState::Open)
        && tab.checks.is_some_and(|c| c.fail > 0)
        && tab.merge.is_none()
}

fn queue_order(a: &TabModel, b: &TabModel) -> Ordering {
    let place = |t: &TabModel| t.position.map_or(u64::MAX, u64::from);
    place(a).cmp(&place(b)).then_with(|| by_need(a, b))
}

fn landing_order(a: &TabModel, b: &TabModel) -> Ordering {
    let line = |t: &TabModel| t.landing.map_or(u32::MAX, |l| l.line);
    line(a).cmp(&line(b)).then_with(|| by_need(a, b))
}

/// Where a tab is, in this order: the sidebar's groups and mission control's
/// stages. Each loop skill at work (a review loop, a CI loop,
/// queue-and-clean) is a stage of its own rather than part of Working.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Stage {
    Needs,
    /// The tabs waiting on another tab (`@tab_waits_on`) not yet done:
    /// its PR merged or it closed.
    Waiting,
    /// The tabs you flagged (M-f) to come back to, whatever Claude does.
    Flagged,
    Failing,
    Working,
    Monitoring,
    Review,
    Ci,
    Queue,
    Scheduled,
    Queued,
    Landing,
    Deploy,
    Merged,
    Idle,
    Later,
    Other,
    /// The tabs of another repository than the one the sidebar is filtered
    /// to whose reminder has come due, after the filtered repository's
    /// groups, so Needs you holds that repository's tabs alone.
    RemindersElsewhere,
    /// The tabs of every repository but the one the sidebar is filtered to.
    OtherRepos,
}

impl Stage {
    pub const ALL: [Stage; 19] = [
        Stage::Needs,
        Stage::Waiting,
        Stage::Flagged,
        Stage::Failing,
        Stage::Working,
        Stage::Monitoring,
        Stage::Review,
        Stage::Ci,
        Stage::Queue,
        Stage::Scheduled,
        Stage::Queued,
        Stage::Landing,
        Stage::Deploy,
        Stage::Merged,
        Stage::Idle,
        Stage::Later,
        Stage::Other,
        Stage::RemindersElsewhere,
        Stage::OtherRepos,
    ];

    pub fn key(self) -> &'static str {
        match self {
            Stage::Needs => "needs",
            Stage::Waiting => "waiting",
            Stage::Flagged => "flagged",
            Stage::Failing => "failing",
            Stage::Working => "working",
            Stage::Monitoring => "monitoring",
            Stage::Review => "review",
            Stage::Ci => "ci",
            Stage::Queue => "queue",
            Stage::Scheduled => "scheduled",
            Stage::Queued => "queued",
            Stage::Landing => "landing",
            Stage::Deploy => "deploy",
            Stage::Merged => "merged",
            Stage::Idle => "idle",
            Stage::Later => "later",
            Stage::Other => "other",
            Stage::RemindersElsewhere => "reminders-elsewhere",
            Stage::OtherRepos => "other-repos",
        }
    }

    /// The stage a key names (`key`), for the folds kept with the layout.
    pub fn from_key(key: &str) -> Option<Stage> {
        Stage::ALL.into_iter().find(|s| s.key() == key)
    }

    pub fn title(self) -> &'static str {
        match self {
            Stage::Needs => "Needs you",
            Stage::Waiting => "Waiting on a tab",
            Stage::Flagged => "Flagged",
            Stage::Failing => "Build failing",
            Stage::Working => "Working",
            Stage::Monitoring => "Monitoring",
            Stage::Review => "Review loop",
            Stage::Ci => "CI loop",
            Stage::Queue => "Queue-and-clean",
            Stage::Scheduled => "Loops",
            Stage::Queued => "In merge queue",
            Stage::Landing => "Landing",
            Stage::Deploy => "Testing Deploy",
            Stage::Merged => "Merged",
            Stage::Idle => "Idle",
            Stage::Later => "Reminders",
            Stage::Other => "Other",
            Stage::RemindersElsewhere => "Reminders elsewhere",
            Stage::OtherRepos => "Other repos",
        }
    }

    /// The badge whose color its header wears.
    pub fn color(self) -> Badge {
        match self {
            Stage::Needs => Badge::Waiting,
            Stage::Waiting => Badge::Queue,
            Stage::Flagged => Badge::Pinned,
            Stage::Failing => Badge::Failing,
            Stage::Working => Badge::Working,
            Stage::Monitoring => Badge::Monitor,
            Stage::Review => Badge::Review,
            Stage::Ci => Badge::Ci,
            Stage::Queue => Badge::Queue,
            Stage::Scheduled => Badge::Scheduled,
            Stage::Queued => Badge::Queued,
            Stage::Landing => Badge::Landing,
            Stage::Deploy => Badge::Deploy,
            Stage::Merged => Badge::Merged,
            Stage::Idle | Stage::Other | Stage::OtherRepos => Badge::Idle,
            Stage::Later => Badge::Later,
            Stage::RemindersElsewhere => Badge::Reminder,
        }
    }

    /// The mark its header leads with: the review loop's and
    /// queue-and-clean's own, which their rows wear too (board 130); none
    /// for a group told apart by its header's color alone.
    pub fn mark(self) -> Option<Mark> {
        match self {
            Stage::Review | Stage::Queue => Some(Mark::of_badge(self.color())),
            _ => None,
        }
    }

    fn order(self, a: &TabModel, b: &TabModel, r: &Rules) -> Ordering {
        match self {
            Stage::Needs => reminders_first(a, b, r),
            Stage::Queued => queue_order(a, b),
            Stage::Landing => landing_order(a, b),
            // By the stage each would have had, then as that stage orders.
            Stage::OtherRepos => {
                let (sa, sb) = (own_stage(a, r), own_stage(b, r));
                let rank = |s: Stage| Stage::ALL.iter().position(|x| *x == s);
                rank(sa).cmp(&rank(sb)).then_with(|| sa.order(a, b, r))
            }
            // By number, so a tab keeps its place as its state changes.
            _ => by_number(a, b),
        }
    }

    fn of_loop(kind: &str) -> Stage {
        match kind {
            "review" => Stage::Review,
            "ci" => Stage::Ci,
            "queue" => Stage::Queue,
            "deploy" => Stage::Deploy,
            "scheduled" => Stage::Scheduled,
            _ => Stage::Working,
        }
    }
}

/// The one stage a tab is in: Other repos for one of another repository
/// than the sidebar's filter, whatever it is doing, or Reminders elsewhere
/// for one of those whose reminder has come due; else the status you set,
/// while it holds; else its own.
pub fn stage_of(tab: &TabModel, r: &Rules) -> Stage {
    if tab.outside_filter {
        return Stage::RemindersElsewhere;
    }
    if tab.elsewhere {
        return Stage::OtherRepos;
    }
    // Waiting, or needing you while it waits: ahead of a flag and a status
    // set by hand either way.
    if waits_on_any(tab, r) {
        return if needs_tab(tab, r) {
            Stage::Needs
        } else {
            Stage::Waiting
        };
    }
    by_hand(tab, r).unwrap_or_else(|| own_stage(tab, r))
}

/// Whether a tab is filed under Waiting on a tab: it waits on a tab not
/// yet done, ahead of a status you set, a flag and its own reading, unless
/// it needs you (its Claude waiting on you or finished, what it loaded
/// ready, a reminder come due), which keeps it under Needs you.
pub fn waiting(tab: &TabModel, r: &Rules) -> bool {
    waits_on_any(tab, r) && !needs_tab(tab, r)
}

/// Whether a tab waits on a tab not yet done, with Settings'
/// `tab_waits_on` on, whether or not it needs you.
fn waits_on_any(tab: &TabModel, r: &Rules) -> bool {
    r.waits && !tab.waits_on.is_empty()
}

/// Whether a sidebar that leaves its Reminders group out (Settings'
/// `sidebar_reminders` off) leaves the tab out: one waiting on a reminder
/// still to come, but not one under Waiting on a tab, which shows there.
pub fn hidden_reminder(tab: &TabModel, r: &Rules) -> bool {
    own_stage(tab, r) == Stage::Later && !waiting(tab, r)
}

/// Whether "Close every Merged tab" closes a tab: its own reading is
/// Merged (one at work again, pinned or waiting on you is elsewhere), and
/// it waits on no other tab, which may still need its worktree.
pub fn closes_as_merged(tab: &TabModel, r: &Rules) -> bool {
    own_stage(tab, r) == Stage::Merged && !waiting(tab, r)
}

/// What a waiting tab's rows say it waits on: `after 12`, `after 12, 15`.
pub fn after_words(tab: &TabModel) -> String {
    let numbers: Vec<String> = tab.waits_on.iter().map(ToString::to_string).collect();
    format!("after {}", numbers.join(", "))
}

/// The words of the kit's chip a tab wears while a status you set holds.
pub const BY_YOU: &str = "set by you";

/// The stages a status can be set to, in the sidebar's order: every group
/// a tab can be in by what it does (not the filter's two).
pub const SETTABLE: [Stage; 15] = [
    Stage::Needs,
    Stage::Failing,
    Stage::Working,
    Stage::Monitoring,
    Stage::Review,
    Stage::Ci,
    Stage::Queue,
    Stage::Scheduled,
    Stage::Queued,
    Stage::Landing,
    Stage::Deploy,
    Stage::Merged,
    Stage::Idle,
    Stage::Later,
    Stage::Other,
];

/// The status you set, while it holds: until Switchboard's own reading of
/// the tab moves from the one it had as you set it. A flag keeps the tab
/// under Flagged, and a reminder under Reminders or, come due, Needs you,
/// whatever you set.
pub fn by_hand(tab: &TabModel, r: &Rules) -> Option<Stage> {
    let (chosen, read) = tab.by_hand?;
    // Kept while the tab waits on another, and holding again once it stops.
    if waiting(tab, r) {
        return None;
    }
    let reminded = reminder_due(tab, r) || reminder_later(tab, r);
    (!tab.pinned && !reminded && own_stage(tab, r) == read).then_some(chosen)
}

/// What choosing a status keeps: `chosen` (`None` for "Let Switchboard
/// decide") with what Switchboard reads now, or nothing when it is the
/// group Switchboard files the tab in already.
pub fn choose(tab: &TabModel, chosen: Option<Stage>, r: &Rules) -> Option<(Stage, Stage)> {
    let read = own_stage(tab, r);
    chosen.filter(|c| *c != read).map(|c| (c, read))
}

/// The value `@tab_status` keeps for a status set to `chosen` while
/// Switchboard reads `read`.
pub fn by_hand_value(chosen: Stage, read: Stage) -> String {
    format!("{}:{}", chosen.key(), read.key())
}

/// `@tab_status` read back: the stage chosen and the one read then.
pub fn by_hand_of(value: &str) -> Option<(Stage, Stage)> {
    let (chosen, read) = value.split_once(':')?;
    Some((Stage::from_key(chosen)?, Stage::from_key(read)?))
}

/// The stage a tab is in by what it is doing: Needs you for a reminder
/// come due, then Flagged for one you flagged, whatever Claude does there,
/// then Needs you, then its PR's place, then the loop it is running, then its state, so a
/// queue-and-clean watching a queued PR shows the PR's place. A merged
/// tab is Merged only while it does nothing: at work again, or watching
/// something, it is filed as any tab doing that is.
pub fn own_stage(tab: &TabModel, r: &Rules) -> Stage {
    if tab.pinned && !reminder_due(tab, r) {
        return Stage::Flagged;
    }
    if needs_tab(tab, r) {
        return Stage::Needs;
    }
    if tab.landing.is_some() {
        return Stage::Landing;
    }
    if testing_deploy(tab) {
        return Stage::Deploy;
    }
    match tab.merge {
        Some(MergeState::Queued) => return Stage::Queued,
        Some(MergeState::Merged) if !tab.state.busy() => return Stage::Merged,
        _ => {}
    }
    // A reminder you set wins over what its checks say until it comes due.
    if !tab.state.busy() && reminder_later(tab, r) {
        return Stage::Later;
    }
    // A tab whose Claude is at work keeps the group its work gives it (its
    // loop's, else Working), and a CI loop, the fix for a failing build,
    // keeps its own watching or not; once the work stops, or while it only
    // watches, the tab is Build failing.
    let ci_at_work = tab.state.busy()
        && (tab.tab_loop.as_ref().is_some_and(|l| l.kind() == "ci")
            || tab.loop_skill.as_deref() == Some("ci"));
    let at_work = ci_at_work || (tab.state.busy() && !monitoring_only(tab));
    if build_failing(tab, r) && !at_work {
        return Stage::Failing;
    }
    if monitoring_only(tab) {
        return Stage::Monitoring;
    }
    if tab.state == TabState::Background
        && let Some(l) = &tab.tab_loop
    {
        return Stage::of_loop(l.kind());
    }
    // Between a loop's rounds, Claude working in the foreground is the loop's too.
    if tab.state.busy()
        && let Some(skill) = &tab.loop_skill
    {
        return Stage::of_loop(skill);
    }
    if tab.state.busy() {
        Stage::Working
    } else if tab.claude.is_some() {
        Stage::Idle
    } else {
        Stage::Other
    }
}

/// Each tab's stage and place as `grouped` lays them out now, for holding
/// them still while you browse (`frozen_from`).
pub type Frozen = HashMap<TabId, (Stage, usize)>;

/// A stage and its tabs, in order.
#[derive(Clone, Debug)]
pub struct Staged<'a> {
    pub stage: Stage,
    pub tabs: Vec<&'a TabModel>,
}

/// The tabs in their stages, in the stages' order, empty ones left out:
/// the sidebar's groups and mission control's stages alike, so the two
/// never place a tab apart. `frozen` keeps each tab it knows in the stage
/// and place it had then, whatever its state since, so tabs hold still
/// while you browse them (going to a tab marks it seen, and states change
/// on their own); a tab opened since goes where its state puts it, after
/// them. A tab waiting on another, or held under Waiting on a tab, is held
/// only while that is still where it goes.
pub fn grouped<'a>(tabs: &'a [TabModel], frozen: Option<&Frozen>, r: &Rules) -> Vec<Staged<'a>> {
    // A tab held under Other repos that the filter no longer sends there (a
    // reminder come due while browsing) leaves it, since that group folds;
    // one held under Reminders elsewhere stays while it is of another
    // repository, its reminder done with or not, and leaves with the filter.
    let held = |t: &TabModel| {
        frozen
            .and_then(|f| f.get(&t.id))
            .copied()
            .filter(|(s, _)| match s {
                Stage::OtherRepos => t.elsewhere,
                Stage::RemindersElsewhere => t.elsewhere || t.outside_filter,
                _ => true,
            })
            // A tab waiting on another, or held under Waiting on a tab, moves
            // as it starts or stops waiting or comes to need you.
            .filter(|(s, _)| {
                let waits = *s == Stage::Waiting || !t.waits_on.is_empty();
                !waits || *s == stage_of(t, r)
            })
    };
    Stage::ALL
        .iter()
        .filter_map(|&stage| {
            let mut in_it: Vec<&TabModel> = tabs
                .iter()
                .filter(|t| held(t).map_or_else(|| stage_of(t, r), |(s, _)| s) == stage)
                .collect();
            in_it.sort_by(|a, b| match (held(a), held(b)) {
                (Some((_, x)), Some((_, y))) => x.cmp(&y),
                (Some(_), None) => Ordering::Less,
                (None, Some(_)) => Ordering::Greater,
                (None, None) => stage.order(a, b, r),
            });
            (!in_it.is_empty()).then_some(Staged { stage, tabs: in_it })
        })
        .collect()
}

/// The tabs in the order the sidebar lists them, one list.
pub fn sidebar_order<'a>(
    tabs: &'a [TabModel],
    frozen: Option<&Frozen>,
    r: &Rules,
) -> Vec<&'a TabModel> {
    grouped(tabs, frozen, r)
        .into_iter()
        .flat_map(|g| g.tabs)
        .collect()
}

/// The tabs under Needs you, then those under Flagged, in the order the
/// sidebar lists them: what M-a walks first, and what the sidebar and
/// mission control count as needing you.
pub fn needs_you<'a>(tabs: &'a [TabModel], r: &Rules) -> Vec<&'a TabModel> {
    [Stage::Needs, Stage::Flagged]
        .into_iter()
        .flat_map(|stage| {
            let mut in_it: Vec<&TabModel> =
                tabs.iter().filter(|t| stage_of(t, r) == stage).collect();
            in_it.sort_by(|a, b| stage.order(a, b, r));
            in_it
        })
        .collect()
}

/// The tabs under Idle, in the order the sidebar lists them: what M-A
/// walks (model.js's `idleTabs`). Only the model can tell an idle tab from
/// one working in the background or looping.
pub fn idle_tabs<'a>(tabs: &'a [TabModel], r: &Rules) -> Vec<&'a TabModel> {
    let mut idle: Vec<&TabModel> = tabs
        .iter()
        .filter(|t| stage_of(t, r) == Stage::Idle)
        .collect();
    idle.sort_by(|a, b| Stage::Idle.order(a, b, r));
    idle
}

/// The tabs under Build failing, in the order the sidebar lists them: what
/// M-a walks after Needs you.
pub fn failing_tabs<'a>(tabs: &'a [TabModel], r: &Rules) -> Vec<&'a TabModel> {
    let mut failing: Vec<&TabModel> = tabs
        .iter()
        .filter(|t| stage_of(t, r) == Stage::Failing)
        .collect();
    failing.sort_by(|a, b| Stage::Failing.order(a, b, r));
    failing
}

/// The tabs under Reminders elsewhere, in the order the sidebar lists
/// them: what M-a walks after Needs you and Build failing.
pub fn reminders_elsewhere<'a>(tabs: &'a [TabModel], r: &Rules) -> Vec<&'a TabModel> {
    let mut due: Vec<&TabModel> = tabs
        .iter()
        .filter(|t| stage_of(t, r) == Stage::RemindersElsewhere)
        .collect();
    due.sort_by(|a, b| Stage::RemindersElsewhere.order(a, b, r));
    due
}

/// Each tab's stage and place as `grouped` lays them out now.
pub fn frozen_from(tabs: &[TabModel], r: &Rules) -> Frozen {
    grouped(tabs, None, r)
        .into_iter()
        .flat_map(|g| g.tabs.into_iter().map(move |t| (t.id, g.stage)))
        .enumerate()
        .map(|(at, (id, stage))| (id, (stage, at)))
        .collect()
}

/// Holds a tab under `stage` in a held layout, after the tabs it already
/// holds, unless it is held there already: a reminder that came due on
/// another repository's tab while you browse is under Reminders elsewhere
/// now, and stays there once going to it has done with the reminder.
pub fn hold_under(frozen: &mut Frozen, tab: TabId, stage: Stage) {
    if frozen.get(&tab).is_some_and(|(s, _)| *s == stage) {
        return;
    }
    let after = frozen.values().map(|(_, at)| at + 1).max().unwrap_or(0);
    frozen.insert(tab, (stage, after));
}

/// The badge a tab wears (render.js's `badgeState`): pinned, whatever else
/// it is, since you pinned it yourself and its words still say what Claude
/// is doing; a reminder come due; else Claude's waiting or done; else its
/// landing, deploy test, or merged PR while it does nothing (at work
/// again, it wears its work's badge, as its group says); for an idle tab
/// its PR's place; else a reminder still to come; else a failing
/// build; else its watch or loop; else its state.
pub fn badge_state(tab: &TabModel, r: &Rules) -> Badge {
    let needs = matches!(tab.state, TabState::Waiting | TabState::Done);
    let loop_badge = |kind: &str| Badge::of_loop(kind).unwrap_or(Badge::Working);
    if tab.pinned {
        Badge::Pinned
    } else if reminder_due(tab, r) {
        Badge::Reminder
    } else if needs {
        if tab.state == TabState::Waiting {
            Badge::Waiting
        } else {
            Badge::Done
        }
    } else if tab.ready.is_some() {
        Badge::Done
    } else if tab.landing.is_some() {
        Badge::Landing
    } else if testing_deploy(tab) {
        Badge::Deploy
    } else if tab.merge == Some(MergeState::Merged) && !tab.state.busy() {
        Badge::Merged
    } else if tab.state == TabState::Idle && tab.merge == Some(MergeState::Queued) {
        Badge::Queued
    } else if !tab.state.busy() && reminder_later(tab, r) {
        Badge::Later
    } else if tab.state == TabState::Idle && build_failing(tab, r) {
        Badge::Failing
    } else if tab.state.busy() && tab.slot.as_ref().is_some_and(|s| s.waiting()) {
        Badge::Slot
    } else if monitoring_only(tab) {
        Badge::Monitor
    } else if let Some(l) = tab
        .tab_loop
        .as_ref()
        .filter(|_| tab.state == TabState::Background)
    {
        loop_badge(l.kind())
    } else if let Some(skill) = tab.loop_skill.as_deref().filter(|_| tab.state.busy()) {
        loop_badge(skill)
    } else {
        match tab.state {
            TabState::Working => Badge::Working,
            TabState::Background => Badge::Background,
            _ => Badge::Idle,
        }
    }
}

/// Where its PR is: `in merge queue at 3`, `merged`; or, landed straight on
/// a branch, `landed on main · 1a2b3c4`, `landed on main without asking`.
pub fn merge_words(tab: &TabModel) -> String {
    if let Some((hash, branch)) = &tab.landed_on {
        return if tab.autopilot_autoland {
            format!("landed on {branch} without asking")
        } else {
            format!("landed on {branch} · {hash}")
        };
    }
    match tab.merge {
        Some(MergeState::Queued) => match tab.position {
            Some(p) if p > 0 => format!("in merge queue at {p}"),
            _ => "in merge queue".into(),
        },
        Some(MergeState::Merged) => "merged".into(),
        None => String::new(),
    }
}

/// Its PR's place in the merge queue: `merging`, `2nd in line to merge`.
pub fn landing_words(tab: &TabModel) -> String {
    match tab.landing {
        None => String::new(),
        Some(l) if l.holding => "merging".into(),
        Some(l) => format!("{} in line to merge", text::ordinal(l.line)),
    }
}

fn reminder_words(tab: &TabModel, r: &Rules) -> Vec<String> {
    if reminder_due(tab, r) {
        vec![match &tab.remind_note {
            Some(note) if !note.is_empty() => format!("reminder: {note}"),
            _ => "reminder".into(),
        }]
    } else if reminder_later(tab, r) {
        let mut words = vec![format!(
            "remind {}",
            crate::ui::when::until(tab.remind_at.unwrap_or(0), r.now_ms)
        )];
        words.extend(tab.remind_note.clone().filter(|n| !n.is_empty()));
        words
    } else {
        Vec::new()
    }
}

fn joined(parts: impl IntoIterator<Item = String>) -> String {
    parts
        .into_iter()
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The review loop's cap question's option that carries the loop on, by
/// which the sidebar knows a wait is that question.
pub const MORE_ROUNDS: &str = "Run 10 more rounds";

/// A tab's `@tab_review_round`, `<round> <cap>` with ` cap` once the loop
/// waits at it: its round, cap and whether it waits.
pub fn review_round_of(value: &str) -> Option<(usize, usize, bool)> {
    let mut words = value.split_whitespace();
    let round = words.next()?.parse().ok()?;
    let cap = words.next()?.parse().ok()?;
    Some((round, cap, words.next() == Some("cap")))
}

/// The round a tab's loop is on, with its cap when codex-review said it:
/// `round 21 of 20`.
pub fn round_words(tab: &TabModel, round: usize) -> String {
    if tab.round_cap > 0 {
        format!("round {} of {}", tab.round, tab.round_cap)
    } else {
        format!("round {round}")
    }
}

/// What a tab is doing, in words: `waiting on you 4m · permission: Bash git
/// push`, `finished 2m ago`, `review loop · round 2`, with its pin, its
/// reminder and its PR's place.
pub fn state_words(tab: &TabModel, r: &Rules) -> String {
    let mut parts = Vec::new();
    if tab.pinned {
        parts.push("pinned".to_string());
    }
    parts.extend(reminder_words(tab, r));
    parts.push(doing_words(tab, r));
    joined(parts)
}

/// What a tab is doing in words, as `state_words` says it without its pin
/// and reminder, for a view that shows those its own way (the phone's
/// drawer).
pub fn doing_words(tab: &TabModel, r: &Rules) -> String {
    let mut parts = Vec::new();
    parts.extend(tab.ready.as_ref().map(|what| format!("{what} ready")));
    // Under a status you set, what Switchboard still reads, which takes the
    // tab back once it changes.
    let state = state_only(tab, r);
    if by_hand(tab, r).is_some() && !state.is_empty() {
        parts.push(format!("Switchboard reads: {state}"));
    } else {
        parts.push(state);
    }
    joined(parts)
}

pub fn state_only(tab: &TabModel, r: &Rules) -> String {
    // The Notes tab: the note it shows.
    if let Some(title) = &tab.notes_open {
        return format!("✎ {title}");
    }
    let now = r.now_secs();
    let since = when::ago(tab.since, now, Said::Short);
    // A PR landing through the merge queue says its place once, as landing
    // words.
    let through_queue = tab.landing.is_some() && tab.merge == Some(MergeState::Queued);
    let merge = joined([
        landing_words(tab),
        if through_queue {
            String::new()
        } else {
            merge_words(tab)
        },
    ]);
    // A merged tab at work again says so first, where a narrow row
    // can't cut it off: its badge is its work's.
    let merged_first = tab.merge == Some(MergeState::Merged) && tab.state.busy();
    let and = |words: String| {
        if merged_first {
            joined([merge.clone(), words])
        } else {
            joined([words, merge.clone()])
        }
    };
    let opt = |o: &Option<String>| o.clone().unwrap_or_default();
    match tab.state {
        TabState::Waiting => {
            let waiting = if since.is_empty() {
                "waiting on you".to_string()
            } else {
                format!("waiting on you {since}")
            };
            let at_cap = if tab.at_cap {
                round_words(tab, tab.round)
            } else {
                String::new()
            };
            and(joined([at_cap, waiting, opt(&tab.wait)]))
        }
        TabState::Done => {
            let finished = if since.is_empty() {
                "finished".to_string()
            } else {
                format!("finished {since} ago")
            };
            // The watches it left running, named as Monitoring names them.
            let watching = if tab.monitors.is_empty() {
                String::new()
            } else {
                joined(std::iter::once("monitoring".to_string()).chain(tab.monitors.clone()))
            };
            and(joined([finished, watching]))
        }
        TabState::Working | TabState::Background
            if let Some(slot) = tab.slot.as_ref().filter(|s| s.waiting()) =>
        {
            and(slot.line())
        }
        TabState::Working => {
            let working = if since.is_empty() {
                "working".to_string()
            } else {
                format!("working {since}")
            };
            let skill = tab
                .loop_skill
                .as_deref()
                .and_then(Badge::of_loop)
                .map(|b| b.look().words.to_string())
                .unwrap_or_default();
            and(joined([
                working,
                skill,
                opt(&tab.phase),
                opt(&tab.activity),
            ]))
        }
        TabState::Background => {
            if let Some(TabLoop::Scheduled(s)) = &tab.tab_loop {
                let left = s.at - r.now_ms;
                // When first: a long prompt is cut at the line's end.
                let when = if left > 60_000 {
                    format!(
                        "next in {}",
                        when::ago(Some((r.now_ms - left).div_euclid(1000)), now, Said::Short)
                    )
                } else {
                    "next tick due".into()
                };
                let prompt = if s.prompt.is_empty() {
                    "loop".to_string()
                } else {
                    s.prompt.clone()
                };
                return and(format!("{when} · {prompt}"));
            }
            if let Some(TabLoop::Run(run)) = &tab.tab_loop {
                return and(match run.kind {
                    "queue" => format!(
                        "queue-and-clean · {}",
                        tab.phase.as_deref().unwrap_or("watching")
                    ),
                    "deploy" => "testing deploy".into(),
                    kind => format!(
                        "{} · {}",
                        Badge::of_loop(kind).map_or(kind, |b| b.look().words),
                        round_words(tab, run.round)
                    ),
                });
            }
            if monitoring_only(tab) {
                return and(monitoring_words(tab));
            }
            let n = tab.background;
            and(format!(
                "working in background · {n} task{}",
                if n == 1 { "" } else { "s" }
            ))
        }
        TabState::Idle => {
            if !merge.is_empty() {
                return merge;
            }
            // A Claude tab's program goes without saying; any other's is named.
            let command = if tab.claude.is_some() {
                String::new()
            } else {
                opt(&tab.command)
            };
            // A routine's tab says when it runs next in place of how long
            // it has been idle.
            #[cfg(feature = "routines")]
            if let Some(at) = tab.routine_next {
                let next = crate::ui::when::stamp(at * 1000, &crate::util::local_at_ms(r.now_ms));
                return joined([format!("routine · next {next}"), command]);
            }
            let idle = if since.is_empty() {
                String::new()
            } else {
                format!("idle for {since}")
            };
            joined([idle, command])
        }
    }
}

/// A PR's checks, review and size in a few marks: `✓12 ✕1 ⏳3`, `approved`,
/// `+340 −80`, failing checks and changes asked for first.
pub fn pr_facts(tab: &TabModel) -> Vec<String> {
    let mut out = Vec::new();
    if let Some(c) = tab.checks {
        let pending = crate::sidebar::text::pending_mark();
        let marks: Vec<String> = [("✓", c.pass), ("✕", c.fail), (pending, c.pending)]
            .iter()
            .filter(|(_, n)| *n > 0)
            .map(|(m, n)| format!("{m}{n}"))
            .collect();
        if !marks.is_empty() {
            out.push(marks.join(" "));
        }
    }
    if let Some(words) = tab.review.as_deref().and_then(|r| match r {
        "APPROVED" => Some("approved"),
        "CHANGES_REQUESTED" => Some("changes requested"),
        "REVIEW_REQUIRED" => Some("review required"),
        _ => None,
    }) {
        out.push(words.into());
    }
    if let Some((add, del)) = tab.size {
        out.push(format!("+{add} −{del}"));
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub const NOW_MS: i64 = 1_800_000_000_000;

    pub fn rules() -> Rules {
        Rules {
            now_ms: NOW_MS,
            reminders: true,
            build_failing: true,
            waits: true,
        }
    }

    pub fn tab(n: u32, name: &str, state: TabState) -> TabModel {
        let mut t = TabModel::new(TabId(n), n as usize, name);
        t.state = state;
        t.claude = Some(SessionRef {
            session_id: "s".into(),
            ..SessionRef::default()
        });
        t
    }

    fn names<'a>(groups: &[Staged<'a>]) -> Vec<(&'static str, Vec<String>)> {
        groups
            .iter()
            .map(|g| {
                (
                    g.stage.title(),
                    g.tabs.iter().map(|t| t.name.clone()).collect(),
                )
            })
            .collect()
    }

    #[test]
    fn a_tab_whose_work_landed_straight_on_a_branch_is_under_merged_saying_where() {
        let r = rules();
        let mut landed = tab(1, "landed", TabState::Idle);
        landed.landed_on = Some(("abc1234".into(), "ux-2-0".into()));
        landed.merge = Some(MergeState::Merged);
        assert_eq!(stage_of(&landed, &r), Stage::Merged);
        assert_eq!(badge_state(&landed, &r), Badge::Merged);
        assert_eq!(state_words(&landed, &r), "landed on ux-2-0 · abc1234");
        // Without asking, as autopilot's "Land without asking" marks it.
        landed.autopilot = true;
        landed.autopilot_autoland = true;
        assert!(
            state_words(&landed, &r).ends_with("landed on ux-2-0 without asking"),
            "{}",
            state_words(&landed, &r)
        );
        // Its queue-and-clean cleaning up has no deploy to test: it is
        // Queue-and-clean's until it stops, then Merged.
        let mut cleaning = landed.clone();
        cleaning.state = TabState::Working;
        cleaning.loop_skill = Some("queue".into());
        assert!(!testing_deploy(&cleaning));
        assert_eq!(stage_of(&cleaning, &r), Stage::Queue);
        assert_eq!(badge_state(&cleaning, &r), Badge::of_loop("queue").unwrap());
        let stopped = TabModel {
            state: TabState::Idle,
            ..cleaning.clone()
        };
        assert_eq!(stage_of(&stopped, &r), Stage::Merged);
        // Still landing, it is under Landing.
        cleaning.landing = Some(Landing {
            holding: true,
            line: 1,
        });
        assert_eq!(stage_of(&cleaning, &r), Stage::Landing);
    }

    #[test]
    fn a_landing_mark_reads_back_its_hash_branch_and_repository_and_nothing_from_less() {
        let mark = landed_mark("abc1234 ux-2-0 main /code/my repo/.git").unwrap();
        assert_eq!(
            mark,
            LandedMark {
                hash: "abc1234".into(),
                branch: "ux-2-0".into(),
                clone_branch: "main".into(),
                repo: "/code/my repo/.git".into(),
            }
        );
        assert_eq!(landed_mark("abc1234 ux-2-0 main"), None);
        assert_eq!(landed_mark(" ux-2-0 main /r/.git"), None);
        assert_eq!(landed_mark(""), None);
        // Only in the landed repository's main clone, on its branch then.
        let place = |git_dir: &str, common_dir: &str, branch: &str| crate::tabs::git::GitPlace {
            branch: branch.into(),
            git_dir: git_dir.into(),
            common_dir: common_dir.into(),
        };
        let repo = "/code/my repo/.git";
        assert!(landed_here(&mark, &place(repo, repo, "main")));
        assert!(!landed_here(&mark, &place(repo, repo, "new-work")));
        let worktree = "/code/my repo/.git/worktrees/next";
        assert!(!landed_here(&mark, &place(worktree, repo, "main")));
        let other = "/code/other/.git";
        assert!(!landed_here(&mark, &place(other, other, "main")));
    }

    fn v(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn the_notes_tab_names_the_note_it_shows() {
        let mut notes = tab(1, "Notes", TabState::Idle);
        notes.command = Some("switchboard".into());
        notes.notes_open = Some("Release plan".into());
        assert_eq!(state_words(&notes, &rules()), "✎ Release plan");
    }

    #[test]
    fn the_idle_tabs_are_the_idle_group_in_its_order() {
        let r = rules();
        let mut later = tab(1, "later", TabState::Idle);
        later.place = 7;
        let mut working = tab(2, "working", TabState::Working);
        working.place = 1;
        let mut bare = tab(3, "no claude", TabState::Idle);
        bare.claude = None;
        // By their numbers, whatever their places.
        let mut first = tab(4, "first", TabState::Idle);
        first.place = 2;
        first.index = 9;
        let tabs = vec![later, working, bare, first];
        let idle: Vec<&str> = idle_tabs(&tabs, &r)
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(idle, ["later", "first"]);
    }

    #[test]
    fn a_group_lists_its_tabs_by_number_whatever_their_state() {
        let r = rules();
        let mut seven = tab(7, "seven", TabState::Working);
        seven.since = Some(1);
        seven.place = 1;
        let mut two = tab(2, "two", TabState::Background);
        two.since = Some(9);
        two.place = 3;
        let mut twelve = tab(12, "twelve", TabState::Working);
        twelve.since = Some(5);
        twelve.place = 2;
        let tabs = vec![seven, two, twelve];
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![("Working", v(&["two", "seven", "twelve"]))]
        );
    }

    #[test]
    fn reminders_are_listed_by_number() {
        let r = rules();
        let now = r.now_secs();
        let remind = |n, name: &str, at| {
            let mut t = tab(n, name, TabState::Idle);
            t.remind_at = Some(now + at);
            t
        };
        let tabs = vec![
            remind(9, "soonest", 60),
            remind(3, "latest", 3600),
            remind(5, "middle", 600),
        ];
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![("Reminders", v(&["latest", "middle", "soonest"]))]
        );
    }

    #[test]
    fn tabs_are_ordered_by_what_needs_you() {
        let r = rules();
        let mut tabs = vec![
            tab(1, "one", TabState::Working),
            tab(2, "two", TabState::Done),
            tab(3, "three", TabState::Waiting),
            tab(4, "four", TabState::Idle),
            tab(5, "five", TabState::Waiting),
        ];
        tabs[0].since = Some(100);
        tabs[1].since = Some(50);
        tabs[2].since = Some(80);
        tabs[4].since = Some(10);
        let order: Vec<usize> = sidebar_order(&tabs, None, &r)
            .iter()
            .map(|t| t.index)
            .collect();
        assert_eq!(order, vec![5, 3, 2, 1, 4]);
    }

    #[test]
    fn filtered_to_a_repository_the_others_tabs_are_under_other_repos_last() {
        let r = rules();
        let mut waiting_elsewhere = tab(1, "api waiting", TabState::Waiting);
        waiting_elsewhere.elsewhere = true;
        let mut idle_elsewhere = tab(2, "web idle", TabState::Idle);
        idle_elsewhere.elsewhere = true;
        let mine = tab(3, "mine working", TabState::Working);
        let mut other = tab(4, "my shell", TabState::Idle);
        other.claude = None;
        let tabs = vec![idle_elsewhere, waiting_elsewhere, mine, other];
        // After Other, ordered by the stage each would have had.
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![
                ("Working", vec!["mine working".to_string()]),
                ("Other", vec!["my shell".to_string()]),
                (
                    "Other repos",
                    vec!["api waiting".to_string(), "web idle".to_string()]
                ),
            ]
        );
        // M-a and M-A pass them by.
        assert!(needs_you(&tabs, &r).is_empty());
        assert!(idle_tabs(&tabs, &r).is_empty());

        // Without the filter, every tab is where it was.
        let unfiltered: Vec<TabModel> = tabs
            .into_iter()
            .map(|mut t| {
                t.elsewhere = false;
                t
            })
            .collect();
        assert_eq!(
            names(&grouped(&unfiltered, None, &r)),
            vec![
                ("Needs you", vec!["api waiting".to_string()]),
                ("Working", vec!["mine working".to_string()]),
                ("Idle", vec!["web idle".to_string()]),
                ("Other", vec!["my shell".to_string()]),
            ]
        );
        assert_eq!(needs_you(&unfiltered, &r).len(), 1);
    }

    #[test]
    fn tabs_with_no_claude_are_other_under_idle_and_each_loop_its_own_group() {
        let r = rules();
        let mut notes = tab(1, "Notes", TabState::Idle);
        notes.claude = None;
        let resting = tab(2, "resting", TabState::Idle);
        let mut relay = tab(3, "Slack relay", TabState::Idle);
        relay.claude = None;
        let mut calendar = tab(4, "Calendar", TabState::Background);
        calendar.tab_loop = Some(TabLoop::Scheduled(Scheduled {
            prompt: "/today".into(),
            at: NOW_MS + 60_000,
        }));
        let mut busy = tab(5, "busy", TabState::Working);
        busy.tab_loop = calendar.tab_loop.clone();
        let mut reviewing = tab(6, "reviewing", TabState::Background);
        reviewing.tab_loop = Some(TabLoop::Run(LoopRun {
            kind: "review",
            round: 1,
        }));
        let tabs = vec![notes, resting, relay, calendar, busy, reviewing];
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![
                ("Working", v(&["busy"])),
                ("Review loop", v(&["reviewing"])),
                ("Loops", v(&["Calendar"])),
                ("Idle", v(&["resting"])),
                ("Other", v(&["Notes", "Slack relay"])),
            ]
        );
    }

    // Filtered to a repository, another's tab whose reminder is due is
    // under Reminders elsewhere, after the filtered repository's groups and
    // before Other repos, and the filtered repository's own stays under
    // Needs you; M-a's Needs you passes it by, and with no filter there is
    // no such group.
    #[test]
    fn another_repositorys_due_reminder_is_under_reminders_elsewhere() {
        let r = rules();
        let mut mine = tab(1, "mine due", TabState::Idle);
        mine.remind_at = Some(1);
        let mut bee = tab(2, "bee due", TabState::Idle);
        bee.remind_at = Some(1);
        bee.outside_filter = true;
        let mut wasp = tab(3, "wasp", TabState::Idle);
        wasp.elsewhere = true;
        let resting = tab(4, "resting", TabState::Idle);
        let tabs = vec![bee, wasp, mine, resting];
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![
                ("Needs you", v(&["mine due"])),
                ("Idle", v(&["resting"])),
                ("Reminders elsewhere", v(&["bee due"])),
                ("Other repos", v(&["wasp"])),
            ]
        );
        assert_eq!(Stage::RemindersElsewhere.color(), Badge::Reminder);
        let walked = |tabs: &[&TabModel]| tabs.iter().map(|t| t.name.clone()).collect::<Vec<_>>();
        assert_eq!(walked(&needs_you(&tabs, &r)), v(&["mine due"]));
        assert_eq!(walked(&reminders_elsewhere(&tabs, &r)), v(&["bee due"]));

        let unfiltered: Vec<TabModel> = tabs
            .into_iter()
            .map(|mut t| {
                t.elsewhere = false;
                t.outside_filter = false;
                t
            })
            .collect();
        assert_eq!(
            names(&grouped(&unfiltered, None, &r)),
            vec![
                ("Needs you", v(&["mine due", "bee due"])),
                ("Idle", v(&["wasp", "resting"])),
            ]
        );
        assert!(reminders_elsewhere(&unfiltered, &r).is_empty());
    }

    // Browsing, a tab held under Reminders elsewhere stays there once its
    // reminder is done with, and leaves it when the filter is cleared.
    #[test]
    fn a_frozen_layout_keeps_a_tab_under_reminders_elsewhere() {
        let r = rules();
        let mut before = vec![
            tab(1, "mine", TabState::Idle),
            tab(2, "bee", TabState::Idle),
        ];
        before[1].outside_filter = true;
        before[1].remind_at = Some(1);
        let frozen = frozen_from(&before, &r);
        let mut seen = before.clone();
        seen[1].outside_filter = false;
        seen[1].elsewhere = true;
        seen[1].remind_at = None;
        assert_eq!(
            names(&grouped(&seen, Some(&frozen), &r)),
            vec![("Idle", v(&["mine"])), ("Reminders elsewhere", v(&["bee"]))]
        );
        let mut cleared = seen.clone();
        cleared[1].elsewhere = false;
        assert_eq!(
            names(&grouped(&cleared, Some(&frozen), &r)),
            vec![("Idle", v(&["mine", "bee"]))]
        );
    }

    // A reminder that came due while browsing, on a tab held under Other
    // repos: held under Reminders elsewhere as you go to it, the tab stays
    // there once its reminder is done with.
    #[test]
    fn a_reminder_due_while_browsing_stays_under_reminders_elsewhere_once_seen() {
        let r = rules();
        let mut before = vec![
            tab(1, "mine", TabState::Idle),
            tab(2, "bee", TabState::Idle),
        ];
        before[1].elsewhere = true;
        let mut frozen = frozen_from(&before, &r);
        hold_under(&mut frozen, TabId(2), Stage::RemindersElsewhere);
        // Gone to, its reminder is done with and the filter marks it
        // elsewhere again.
        assert_eq!(
            names(&grouped(&before, Some(&frozen), &r)),
            vec![("Idle", v(&["mine"])), ("Reminders elsewhere", v(&["bee"]))]
        );
        let held = frozen.clone();
        hold_under(&mut frozen, TabId(2), Stage::RemindersElsewhere);
        assert_eq!(frozen, held);
    }

    // Browsing a filtered sidebar, a tab held under Other repos that the
    // filter keeps out of it now (its reminder come due) leaves the folded
    // group; one still of another repository stays held there.
    #[test]
    fn a_frozen_layout_lets_a_due_reminder_out_of_other_repos() {
        let r = rules();
        let mut before = vec![
            tab(1, "mine", TabState::Idle),
            tab(2, "bee", TabState::Idle),
            tab(3, "wasp", TabState::Idle),
        ];
        before[1].elsewhere = true;
        before[2].elsewhere = true;
        let frozen = frozen_from(&before, &r);
        let mut after = before.clone();
        after[1].elsewhere = false;
        after[1].outside_filter = true;
        after[1].remind_at = Some(1);
        assert_eq!(
            names(&grouped(&after, Some(&frozen), &r)),
            vec![
                ("Idle", v(&["mine"])),
                ("Reminders elsewhere", v(&["bee"])),
                ("Other repos", v(&["wasp"])),
            ]
        );
    }

    #[test]
    fn a_frozen_layout_keeps_each_tab_in_its_group_and_place() {
        let r = rules();
        let mut before = vec![
            tab(1, "one", TabState::Idle),
            tab(2, "two", TabState::Done),
            tab(3, "three", TabState::Working),
            tab(4, "four", TabState::Idle),
        ];
        before[1].since = Some(10);
        let frozen = frozen_from(&before, &r);
        let mut after = before.clone();
        after[0].state = TabState::Waiting;
        after[0].since = Some(20);
        after[1].state = TabState::Idle;
        after[1].since = None;
        after[3].state = TabState::Working;
        let mut five = tab(5, "five", TabState::Waiting);
        five.since = Some(5);
        after.push(five);
        assert_eq!(
            names(&grouped(&after, Some(&frozen), &r)),
            vec![
                ("Needs you", v(&["two", "five"])),
                ("Working", v(&["three"])),
                ("Idle", v(&["one", "four"])),
            ]
        );
        assert_eq!(
            names(&grouped(&after, None, &r)),
            vec![
                ("Needs you", v(&["five", "one"])),
                ("Working", v(&["three", "four"])),
                ("Idle", v(&["two"])),
            ],
            "unfrozen, the live order"
        );
    }

    #[test]
    fn merge_queue_and_merged_tabs_have_groups_of_their_own() {
        let r = rules();
        let queued = |n, name: &str, state, position| {
            let mut t = tab(n, name, state);
            t.merge = Some(MergeState::Queued);
            t.position = Some(position);
            t
        };
        let mut landed = tab(4, "landed", TabState::Idle);
        landed.merge = Some(MergeState::Merged);
        let tabs = vec![
            tab(1, "idle one", TabState::Idle),
            queued(2, "queued third", TabState::Idle, 3),
            queued(3, "queued first", TabState::Working, 1),
            landed,
            queued(5, "asking", TabState::Waiting, 2),
        ];
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![
                ("Needs you", v(&["asking"])),
                ("In merge queue", v(&["queued first", "queued third"])),
                ("Merged", v(&["landed"])),
                ("Idle", v(&["idle one"])),
            ]
        );
        assert_eq!(state_words(&tabs[1], &r), "in merge queue at 3");
        assert_eq!(state_words(&tabs[3], &r), "merged");
        assert_eq!(
            state_words(&tabs[4], &r),
            "waiting on you · in merge queue at 2"
        );
        assert_eq!(badge_state(&tabs[1], &r), Badge::Queued);
        assert_eq!(badge_state(&tabs[3], &r), Badge::Merged);
        assert_eq!(
            badge_state(&tabs[2], &r),
            Badge::Working,
            "a queued tab working keeps its spinner"
        );
    }

    #[test]
    fn landing_tabs_are_in_the_landing_queues_order() {
        let r = rules();
        let landing = |n, name: &str, holding, line| {
            let mut t = tab(n, name, TabState::Working);
            t.landing = Some(Landing { holding, line });
            t
        };
        let tabs = vec![
            tab(1, "elsewhere", TabState::Working),
            landing(2, "second", false, 3),
            landing(3, "lander", true, 1),
            landing(4, "first", false, 2),
        ];
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![
                ("Working", v(&["elsewhere"])),
                ("Landing", v(&["lander", "first", "second"])),
            ]
        );
        assert_eq!(state_words(&tabs[1], &r), "working · 3rd in line to merge");
        assert_eq!(state_words(&tabs[2], &r), "working · merging");
        assert_eq!(badge_state(&tabs[2], &r), Badge::Landing);

        // A tab whose PR is in the merge queue lands too, by its place.
        let mut queued = tab(5, "queued pr", TabState::Idle);
        queued.merge = Some(MergeState::Queued);
        queued.position = Some(2);
        queued.landing = Some(Landing {
            holding: false,
            line: 2,
        });
        assert_eq!(state_words(&queued, &r), "2nd in line to merge");
        let mut all = tabs.clone();
        all.push(queued);
        assert_eq!(
            names(&grouped(&all, None, &r)),
            vec![
                ("Working", v(&["elsewhere"])),
                ("Landing", v(&["lander", "first", "queued pr", "second"])),
            ],
            "landing either way is one group"
        );
    }

    #[test]
    fn a_failing_build_is_a_group_of_its_own_and_a_ci_loop_at_work_on_it_another() {
        let r = rules();
        let pr = |n, name: &str, state, pr_state, fail| {
            let mut t = tab(n, name, state);
            t.pr = Some(10 + u64::from(n));
            t.pr_state = Some(pr_state);
            t.checks = Some(Checks {
                pass: 1,
                fail,
                pending: 0,
            });
            t
        };
        let mut queued = pr(5, "red queued", TabState::Idle, PrState::Open, 1);
        queued.merge = Some(MergeState::Queued);
        queued.position = Some(1);
        let mut ci = pr(6, "red ci loop", TabState::Background, PrState::Open, 1);
        ci.background = 1;
        ci.tab_loop = Some(TabLoop::Run(LoopRun {
            kind: "ci",
            round: 2,
        }));
        let tabs = vec![
            pr(1, "green", TabState::Idle, PrState::Open, 0),
            pr(7, "red closed", TabState::Idle, PrState::Closed, 1),
            pr(2, "red idle", TabState::Idle, PrState::Open, 1),
            pr(3, "red working", TabState::Working, PrState::Open, 2),
            pr(4, "red asking", TabState::Waiting, PrState::Open, 1),
            queued,
            ci,
        ];
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![
                ("Needs you", v(&["red asking"])),
                ("Build failing", v(&["red idle"])),
                ("Working", v(&["red working"])),
                ("CI loop", v(&["red ci loop"])),
                ("In merge queue", v(&["red queued"])),
                ("Idle", v(&["green", "red closed"])),
            ]
        );
        let mut stopped = tabs[2].clone();
        stopped.loop_skill = Some("ci".into());
        assert_eq!(stage_of(&stopped, &r), Stage::Failing);
        assert_eq!(badge_state(&tabs[2], &r), Badge::Failing);
        assert_eq!(badge_state(&tabs[3], &r), Badge::Working);
        let off = Rules {
            build_failing: false,
            ..r
        };
        assert_eq!(stage_of(&tabs[2], &off), Stage::Idle);
    }

    #[test]
    fn a_failing_tab_at_work_is_under_working_or_its_loop_and_build_failing_once_it_stops() {
        let r = rules();
        let failing = |state| {
            let mut t = tab(1, "red", state);
            t.pr = Some(12345);
            t.pr_state = Some(PrState::Open);
            t.checks = Some(Checks {
                pass: 1,
                fail: 1,
                pending: 0,
            });
            t
        };
        let working = failing(TabState::Working);
        assert_eq!(stage_of(&working, &r), Stage::Working);
        assert_eq!(badge_state(&working, &r), Badge::Working);
        assert_eq!(failing_tabs(std::slice::from_ref(&working), &r).len(), 0);
        let idle = failing(TabState::Idle);
        assert_eq!(stage_of(&idle, &r), Stage::Failing);
        assert_eq!(failing_tabs(std::slice::from_ref(&idle), &r).len(), 1);
        let mut reviewing = failing(TabState::Working);
        reviewing.loop_skill = Some("review".into());
        assert_eq!(stage_of(&reviewing, &r), Stage::Review);
        let mut previewing = failing(TabState::Working);
        previewing.loop_skill = Some("deploy".into());
        assert_eq!(stage_of(&previewing, &r), Stage::Deploy);
        let mut timed = failing(TabState::Background);
        timed.tab_loop = Some(TabLoop::Scheduled(Scheduled {
            prompt: "/today".into(),
            at: NOW_MS + 60_000,
        }));
        assert_eq!(stage_of(&timed, &r), Stage::Scheduled);
        // Only watching, its finished turn seen: Build failing; not yet
        // seen, Needs you.
        let mut watching = failing(TabState::Background);
        watching.background = 1;
        watching.monitors = vec!["CI".into()];
        assert_eq!(stage_of(&watching, &r), Stage::Failing);
        let finished = TabModel {
            state: TabState::Done,
            ..watching.clone()
        };
        assert_eq!(stage_of(&finished, &r), Stage::Needs);
        assert_eq!(stage_of(&failing(TabState::Waiting), &r), Stage::Needs);
        // A status set by hand to Build failing still walks with M-a, and
        // one recorded against Build failing lapses once the tab works.
        let mut set = idle.clone();
        set.by_hand = choose(&set, Some(Stage::Review), &r);
        assert_eq!(stage_of(&set, &r), Stage::Review);
        set.state = TabState::Working;
        assert_eq!(stage_of(&set, &r), Stage::Working);
        let mut pinned_status = working.clone();
        pinned_status.by_hand = choose(&pinned_status, Some(Stage::Failing), &r);
        assert_eq!(stage_of(&pinned_status, &r), Stage::Failing);
        assert_eq!(
            failing_tabs(std::slice::from_ref(&pinned_status), &r).len(),
            1
        );
    }

    #[test]
    fn background_work_monitors_and_loops_read_as_they_are() {
        let r = rules();
        let mut bg = tab(9, "review", TabState::Background);
        bg.background = 2;
        assert_eq!(state_words(&bg, &r), "working in background · 2 tasks");
        let done = tab(8, "done", TabState::Done);
        assert_eq!(
            names(&grouped(&[bg.clone(), done], None, &r)),
            vec![("Needs you", v(&["done"])), ("Working", v(&["review"]))]
        );
        let mut watcher = tab(7, "watcher", TabState::Background);
        watcher.background = 1;
        watcher.monitors = vec!["CI on #12".into()];
        assert_eq!(stage_of(&watcher, &r), Stage::Monitoring);
        assert_eq!(state_words(&watcher, &r), "monitoring · CI on #12");
        // A turn that ended over its watches, not yet seen: Needs you, the
        // watches named.
        let finished = TabModel {
            state: TabState::Done,
            ..watcher.clone()
        };
        assert_eq!(stage_of(&finished, &r), Stage::Needs);
        assert_eq!(badge_state(&finished, &r), Badge::Done);
        assert_eq!(
            state_words(&finished, &r),
            "finished · monitoring · CI on #12"
        );
        watcher.background = 2;
        assert_eq!(stage_of(&watcher, &r), Stage::Working, "other work as well");
        let mut looped = bg.clone();
        looped.tab_loop = Some(TabLoop::Run(LoopRun {
            kind: "ci",
            round: 3,
        }));
        assert_eq!(state_words(&looped, &r), "CI loop · round 3");
        looped.tab_loop = Some(TabLoop::Run(LoopRun {
            kind: "queue",
            round: 1,
        }));
        assert_eq!(state_words(&looped, &r), "queue-and-clean · watching");
        looped.phase = Some("waiting for the landing lock".into());
        assert_eq!(
            state_words(&looped, &r),
            "queue-and-clean · waiting for the landing lock"
        );
        looped.tab_loop = Some(TabLoop::Run(LoopRun {
            kind: "review",
            round: 2,
        }));
        assert_eq!(state_words(&looped, &r), "review loop · round 2");
        assert_eq!(badge_state(&looped, &r), Badge::Review);
        // codex-review's round and cap, the hands-free cap the branch's.
        let (round, cap, waits) = review_round_of("21 20 cap").unwrap();
        looped.round = round;
        looped.round_cap = cap;
        assert_eq!(state_words(&looped, &r), "review loop · round 21 of 20");
        let mut capped = tab(7, "c", TabState::Waiting);
        capped.round = round;
        capped.round_cap = cap;
        capped.at_cap = waits;
        assert_eq!(state_words(&capped, &r), "round 21 of 20 · waiting on you");
        assert_eq!(review_round_of("3 20"), Some((3, 20, false)));
        let mut working = tab(6, "w", TabState::Working);
        working.loop_skill = Some("queue".into());
        working.phase = Some("testing".into());
        working.activity = Some("Run the tests".into());
        assert_eq!(
            state_words(&working, &r),
            "working · queue-and-clean · testing · Run the tests"
        );
        let mut oncall = tab(5, "on call", TabState::Background);
        oncall.tab_loop = Some(TabLoop::Scheduled(Scheduled {
            prompt: "/oncall".into(),
            at: NOW_MS + 7 * 60_000 + 5_000,
        }));
        assert_eq!(stage_of(&oncall, &r), Stage::Scheduled);
        assert_eq!(state_words(&oncall, &r), "next in 7m · /oncall");
        // A queue-and-clean whose test run was moved to the background, its
        // turn over, is still queue-and-clean's.
        let mut moved = tab(7, "tests moved", TabState::Background);
        moved.background = 1;
        moved.loop_skill = Some("queue".into());
        assert_eq!(stage_of(&moved, &r), Stage::Queue);
    }

    #[test]
    fn a_tab_says_what_claude_does_and_waits_on() {
        let r = rules();
        let now = r.now_secs();
        let mut t = tab(1, "x", TabState::Working);
        t.since = Some(now - 120);
        t.activity = Some("Run the full test suite".into());
        assert_eq!(state_words(&t, &r), "working 2m · Run the full test suite");
        t.loop_skill = Some("review".into());
        assert_eq!(
            state_words(&t, &r),
            "working 2m · review loop · Run the full test suite"
        );
        assert_eq!(stage_of(&t, &r), Stage::Review);
        t.loop_skill = None;
        t.state = TabState::Waiting;
        t.wait = Some("permission: Bash git push".into());
        assert_eq!(
            state_words(&t, &r),
            "waiting on you 2m · permission: Bash git push"
        );
        let mut idle = tab(2, "Fix #12", TabState::Idle);
        idle.since = Some(now - 300);
        assert_eq!(state_words(&idle, &r), "idle for 5m");
        idle.claude = None;
        idle.command = Some("cat".into());
        assert_eq!(state_words(&idle, &r), "idle for 5m · cat");
    }

    #[test]
    fn flagged_tabs_are_a_group_below_needs_you_whatever_claude_does() {
        let r = rules();
        let mut pinned = tab(1, "pinned", TabState::Idle);
        pinned.pinned = true;
        let mut asking_flagged = tab(2, "flagged asking", TabState::Waiting);
        asking_flagged.pinned = true;
        asking_flagged.since = Some(5);
        let mut waiting = tab(3, "waiting", TabState::Waiting);
        waiting.since = Some(10);
        let tabs = vec![pinned.clone(), asking_flagged, waiting];
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![
                ("Needs you", v(&["waiting"])),
                ("Flagged", v(&["pinned", "flagged asking"])),
            ]
        );
        // M-a walks Needs you first, then the flagged tabs.
        let walked: Vec<&str> = needs_you(&tabs, &r)
            .iter()
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(walked, ["waiting", "pinned", "flagged asking"]);
        assert_eq!(Stage::Flagged.color(), Badge::Pinned);
        assert_eq!(Stage::from_key("flagged"), Some(Stage::Flagged));
        // Unflagged, a tab goes back where Switchboard files it.
        let mut unflagged = tabs[1].clone();
        unflagged.pinned = false;
        assert_eq!(stage_of(&unflagged, &r), Stage::Needs);
        // A reminder come due on a flagged tab takes it to Needs you.
        let mut due = pinned.clone();
        due.remind_at = Some(r.now_secs() - 5);
        assert_eq!(stage_of(&due, &r), Stage::Needs);
        for state in [TabState::Waiting, TabState::Done, TabState::Working] {
            let t = TabModel {
                state,
                ..pinned.clone()
            };
            assert_eq!(badge_state(&t, &r), Badge::Pinned);
        }
        let asking = TabModel {
            state: TabState::Waiting,
            ..pinned.clone()
        };
        assert_eq!(state_words(&asking, &r), "pinned · waiting on you");
        pinned.claude = None;
        pinned.pinned = false;
        assert_eq!(stage_of(&pinned, &r), Stage::Other);
    }

    #[cfg(feature = "routines")]
    #[test]
    fn a_routines_idle_tab_says_when_it_runs_next() {
        let r = rules();
        let mut t = tab(1, "Triage", TabState::Idle);
        t.routine_next = Some(r.now_secs() + 3600);
        let next = crate::ui::when::stamp(
            (r.now_secs() + 3600) * 1000,
            &crate::util::local_at_ms(r.now_ms),
        );
        assert_eq!(state_words(&t, &r), format!("routine · next {next}"));
        t.state = TabState::Working;
        assert!(
            !state_words(&t, &r).contains("routine"),
            "a run says it works"
        );
    }

    #[test]
    fn a_tab_whose_diff_is_ready_needs_you_with_the_done_mark() {
        let r = rules();
        let mut t = tab(1, "x", TabState::Idle);
        t.claude = None;
        assert_eq!(stage_of(&t, &r), Stage::Other);
        t.ready = Some("Diff".into());
        assert_eq!(stage_of(&t, &r), Stage::Needs);
        assert_eq!(badge_state(&t, &r), Badge::Done);
        assert!(
            state_words(&t, &r).starts_with("Diff ready"),
            "{}",
            state_words(&t, &r)
        );
        // Claude waiting there outranks it.
        t.state = TabState::Waiting;
        assert_eq!(badge_state(&t, &r), Badge::Waiting);
    }

    #[test]
    fn a_reminder_waits_under_reminders_then_needs_you_once_due() {
        let r = rules();
        let now = r.now_secs();
        let mut t = tab(1, "x", TabState::Idle);
        t.claude = None;
        t.remind_at = Some(now + 90 * 60 + 30);
        t.remind_note = Some("check the deploy".into());
        assert_eq!(stage_of(&t, &r), Stage::Later);
        assert_eq!(stage_of(&t, &r), Stage::Later);
        assert_eq!(badge_state(&t, &r), Badge::Later);
        assert!(
            state_words(&t, &r).starts_with("remind in 1h 31m · check the deploy"),
            "{}",
            state_words(&t, &r)
        );
        let asking = TabModel {
            state: TabState::Waiting,
            ..t.clone()
        };
        assert_eq!(stage_of(&asking, &r), Stage::Needs);
        assert_eq!(badge_state(&asking, &r), Badge::Waiting);
        assert!(state_words(&asking, &r).ends_with("check the deploy · waiting on you"));
        assert_eq!(needs_you(std::slice::from_ref(&asking), &r).len(), 1);
        let busy = TabModel {
            state: TabState::Working,
            ..t.clone()
        };
        assert_eq!(stage_of(&busy, &r), Stage::Working);
        assert_eq!(badge_state(&busy, &r), Badge::Working);
        let merged = TabModel {
            merge: Some(MergeState::Merged),
            ..t.clone()
        };
        assert_eq!(stage_of(&merged, &r), Stage::Merged);
        // Come due, it needs you, ahead of the tabs waiting on you.
        let mut due = t.clone();
        due.remind_at = Some(now - 5);
        let mut waiting = tab(99, "waiting", TabState::Waiting);
        waiting.since = Some(1);
        let tabs = vec![waiting, due.clone()];
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![("Needs you", v(&["x", "waiting"]))]
        );
        assert_eq!(state_words(&due, &r), "reminder: check the deploy");
        assert_eq!(badge_state(&due, &r), Badge::Reminder);
        let off = Rules {
            reminders: false,
            ..r
        };
        assert_eq!(stage_of(&due, &off), Stage::Other);
    }

    #[test]
    fn a_reminder_to_come_wins_over_a_failing_build_until_due() {
        let r = rules();
        let now = r.now_secs();
        let mut t = tab(1, "x", TabState::Idle);
        t.pr_state = Some(PrState::Open);
        t.checks = Some(Checks {
            pass: 0,
            fail: 1,
            pending: 0,
        });
        assert_eq!(stage_of(&t, &r), Stage::Failing);
        t.remind_at = Some(now + 60 * 60);
        assert_eq!(stage_of(&t, &r), Stage::Later);
        assert_eq!(badge_state(&t, &r), Badge::Later);
        let mut due = t.clone();
        due.remind_at = Some(now - 5);
        assert_eq!(stage_of(&due, &r), Stage::Needs);
        assert_eq!(badge_state(&due, &r), Badge::Reminder);
        let busy = TabModel {
            state: TabState::Working,
            ..t.clone()
        };
        assert_eq!(stage_of(&busy, &r), Stage::Working);
        let mut fixing = busy.clone();
        fixing.loop_skill = Some("ci".into());
        assert_eq!(stage_of(&fixing, &r), Stage::Ci);
        let off = Rules {
            reminders: false,
            ..r
        };
        assert_eq!(stage_of(&t, &off), Stage::Failing);
        assert_eq!(badge_state(&t, &off), Badge::Failing);
    }

    #[test]
    fn a_merged_tab_testing_its_deploy_is_before_merged() {
        let r = rules();
        let merged = |n, name: &str, state| {
            let mut t = tab(n, name, state);
            t.merge = Some(MergeState::Merged);
            t
        };
        let mut waiting_deploy = merged(1, "waiting on deploy", TabState::Background);
        waiting_deploy.tab_loop = Some(TabLoop::Run(LoopRun {
            kind: "deploy",
            round: 1,
        }));
        let mut recording = merged(2, "recording", TabState::Working);
        recording.loop_skill = Some("queue".into());
        let mut approve = merged(3, "approve the video", TabState::Waiting);
        approve.loop_skill = Some("deploy".into());
        let tabs = vec![
            waiting_deploy,
            recording,
            approve,
            merged(4, "done with it", TabState::Idle),
        ];
        assert_eq!(
            names(&grouped(&tabs, None, &r)),
            vec![
                ("Needs you", v(&["approve the video"])),
                ("Testing Deploy", v(&["waiting on deploy", "recording"])),
                ("Merged", v(&["done with it"])),
            ]
        );
        // Merged and at work again wears its work's badge; waiting still wins.
        let busy = merged(5, "b", TabState::Working);
        assert_eq!(badge_state(&busy, &r), Badge::Working);
        let asking = merged(6, "a", TabState::Waiting);
        assert_eq!(badge_state(&asking, &r), Badge::Waiting);
    }

    #[test]
    fn a_merged_tab_is_under_merged_only_while_it_does_nothing() {
        let r = rules();
        let merged = |state| {
            let mut t = tab(1, "merged", state);
            t.merge = Some(MergeState::Merged);
            t
        };
        let working = merged(TabState::Working);
        assert_eq!(stage_of(&working, &r), Stage::Working);
        assert_eq!(badge_state(&working, &r), Badge::Working);
        // Merged first, where a narrow row can't cut it off.
        assert!(
            state_words(&working, &r).starts_with("merged"),
            "{}",
            state_words(&working, &r)
        );
        let mut looping = merged(TabState::Background);
        looping.tab_loop = Some(TabLoop::Run(LoopRun {
            kind: "review",
            round: 1,
        }));
        assert_eq!(stage_of(&looping, &r), Stage::Review);
        assert_eq!(badge_state(&looping, &r), Badge::of_loop("review").unwrap());
        let mut watching = merged(TabState::Background);
        watching.background = 1;
        watching.monitors = vec!["CI".into()];
        assert_eq!(stage_of(&watching, &r), Stage::Monitoring);
        assert_eq!(badge_state(&watching, &r), Badge::Monitor);
        let idle = merged(TabState::Idle);
        assert_eq!(stage_of(&idle, &r), Stage::Merged);
        assert_eq!(badge_state(&idle, &r), Badge::Merged);
    }

    #[test]
    fn every_state_a_tab_can_be_in_has_its_group() {
        let r = rules();
        let now = r.now_secs();
        let run = |kind| Some(TabLoop::Run(LoopRun { kind, round: 1 }));
        let at_work = |n, name: &str, state, skill: &str| {
            let mut t = tab(n, name, state);
            if state == TabState::Background {
                t.background = 1;
                t.tab_loop = run(match skill {
                    "review" => "review",
                    "ci" => "ci",
                    _ => "queue",
                });
            } else {
                t.loop_skill = Some(skill.into());
            }
            t
        };
        let mut pinned = tab(3, "pinned", TabState::Idle);
        pinned.pinned = true;
        let mut due = tab(4, "reminder due", TabState::Idle);
        due.remind_at = Some(now - 5);
        let mut later = tab(5, "reminder to come", TabState::Idle);
        later.remind_at = Some(now + 600);
        let landing = |n, name: &str, holding| {
            let mut t = tab(n, name, TabState::Working);
            t.landing = Some(Landing { holding, line: 1 });
            t
        };
        let mut deploy = tab(8, "testing a deploy", TabState::Background);
        deploy.merge = Some(MergeState::Merged);
        deploy.tab_loop = run("deploy");
        let mut queued = tab(9, "in a merge queue", TabState::Idle);
        queued.merge = Some(MergeState::Queued);
        let mut merged = tab(10, "merged", TabState::Idle);
        merged.merge = Some(MergeState::Merged);
        let failing = |n, name: &str, state| {
            let mut t = tab(n, name, state);
            t.pr_state = Some(PrState::Open);
            t.checks = Some(Checks {
                pass: 0,
                fail: 1,
                pending: 0,
            });
            t
        };
        let mut fixing = failing(12, "a CI loop fixing it", TabState::Working);
        fixing.loop_skill = Some("ci".into());
        let mut watching = tab(13, "monitoring only", TabState::Background);
        watching.background = 1;
        watching.monitors = vec!["CI".into()];
        let mut timed = tab(20, "a /loop", TabState::Background);
        timed.tab_loop = Some(TabLoop::Scheduled(Scheduled {
            prompt: "/today".into(),
            at: NOW_MS + 60_000,
        }));
        let mut bare = tab(23, "no Claude", TabState::Idle);
        bare.claude = None;
        let tabs = vec![
            (tab(1, "waiting", TabState::Waiting), Stage::Needs),
            (tab(2, "done", TabState::Done), Stage::Needs),
            (pinned, Stage::Flagged),
            (due, Stage::Needs),
            (later, Stage::Later),
            (landing(6, "landing", true), Stage::Landing),
            (landing(7, "waiting to land", false), Stage::Landing),
            (deploy, Stage::Deploy),
            (queued, Stage::Queued),
            (merged, Stage::Merged),
            (failing(11, "build failing", TabState::Idle), Stage::Failing),
            (fixing, Stage::Ci),
            (watching, Stage::Monitoring),
            (
                at_work(14, "review working", TabState::Working, "review"),
                Stage::Review,
            ),
            (
                at_work(
                    15,
                    "review in the background",
                    TabState::Background,
                    "review",
                ),
                Stage::Review,
            ),
            (
                at_work(16, "CI working", TabState::Working, "ci"),
                Stage::Ci,
            ),
            (
                at_work(17, "CI in the background", TabState::Background, "ci"),
                Stage::Ci,
            ),
            (
                at_work(18, "queue working", TabState::Working, "queue"),
                Stage::Queue,
            ),
            (
                at_work(19, "queue in the background", TabState::Background, "queue"),
                Stage::Queue,
            ),
            (timed, Stage::Scheduled),
            (tab(21, "working", TabState::Working), Stage::Working),
            (tab(22, "idle", TabState::Idle), Stage::Idle),
            (bare, Stage::Other),
        ];
        let models: Vec<TabModel> = tabs.iter().map(|(t, _)| t.clone()).collect();
        let shown: HashMap<String, Stage> = grouped(&models, None, &r)
            .into_iter()
            .flat_map(|g| g.tabs.into_iter().map(move |t| (t.name.clone(), g.stage)))
            .collect();
        for (t, stage) in &tabs {
            assert_eq!(shown.get(&t.name), Some(stage), "{}", t.name);
        }
        assert_eq!(Stage::Queue.title(), "Queue-and-clean");
        assert_eq!(Stage::Scheduled.title(), "Loops");
    }

    #[test]
    fn a_prs_facts_read_in_a_few_marks() {
        let mut t = tab(1, "x", TabState::Idle);
        t.checks = Some(Checks {
            pass: 12,
            fail: 1,
            pending: 3,
        });
        t.review = Some("APPROVED".into());
        t.size = Some((340, 80));
        assert_eq!(pr_facts(&t), vec!["✓12 ✕1 ◌3", "approved", "+340 −80"]);
    }

    #[test]
    fn a_status_set_by_hand_holds_until_switchboards_reading_changes() {
        let r = rules();
        let mut t = tab(8, "handoff", TabState::Idle);
        t.by_hand = choose(&t, Some(Stage::Review), &r);
        assert_eq!(t.by_hand, Some((Stage::Review, Stage::Idle)));
        assert_eq!(stage_of(&t, &r), Stage::Review);
        assert_eq!(badge_state(&t, &r), Badge::Idle, "it keeps its own mark");
        t.since = Some(r.now_secs() - 58 * 60);
        assert_eq!(state_words(&t, &r), "Switchboard reads: idle for 58m");
        t.state = TabState::Working;
        assert_eq!(stage_of(&t, &r), Stage::Working);
        assert_eq!(by_hand(&t, &r), None);
    }

    #[test]
    fn needs_you_set_while_working_lasts_until_it_stops() {
        let r = rules();
        let mut t = tab(3, "build", TabState::Working);
        t.by_hand = choose(&t, Some(Stage::Needs), &r);
        assert_eq!(stage_of(&t, &r), Stage::Needs);
        t.activity = Some("Edit main.rs".into());
        assert_eq!(stage_of(&t, &r), Stage::Needs, "still working");
        t.state = TabState::Idle;
        assert_eq!(stage_of(&t, &r), Stage::Idle);
    }

    #[test]
    fn letting_switchboard_decide_or_choosing_its_group_clears_it() {
        let r = rules();
        let t = tab(4, "idle", TabState::Idle);
        assert_eq!(choose(&t, None, &r), None);
        assert_eq!(choose(&t, Some(Stage::Idle), &r), None);
        let value = by_hand_value(Stage::Review, Stage::Idle);
        assert_eq!(by_hand_of(&value), Some((Stage::Review, Stage::Idle)));
    }

    #[test]
    fn a_tab_waiting_on_another_is_filed_there_over_a_failing_build_a_flag_and_a_status() {
        let r = rules();
        let mut t = tab(14, "retry banner", TabState::Idle);
        t.pr_state = Some(PrState::Open);
        t.checks = Some(Checks {
            pass: 3,
            fail: 1,
            pending: 0,
        });
        t.by_hand = choose(&t, Some(Stage::Review), &r);
        assert_eq!(t.by_hand, Some((Stage::Review, Stage::Failing)));
        t.waits_on = vec![12];
        assert_eq!(stage_of(&t, &r), Stage::Waiting);
        assert_eq!(after_words(&t), "after 12");
        assert_eq!(by_hand(&t, &r), None, "no set by you chip while it waits");
        assert!(!state_words(&t, &r).contains("Switchboard reads"));
        t.pinned = true;
        assert_eq!(stage_of(&t, &r), Stage::Waiting);
        t.pinned = false;
        // Tab 12 done: the status set by hand holds again, its reading kept.
        t.waits_on.clear();
        assert_eq!(stage_of(&t, &r), Stage::Review);
        // With the setting off it is where it would be.
        t.waits_on = vec![12, 15];
        let off = Rules { waits: false, ..r };
        assert_eq!(stage_of(&t, &off), Stage::Review);
        assert_eq!(after_words(&t), "after 12, 15");
    }

    #[test]
    fn a_waiting_tab_whose_claude_needs_you_is_under_needs_you() {
        let r = rules();
        for state in [TabState::Waiting, TabState::Done] {
            let mut t = tab(14, "retry banner", state);
            t.waits_on = vec![12];
            assert_eq!(stage_of(&t, &r), Stage::Needs);
            assert!(!waiting(&t, &r));
            // Ahead of a flag and a status set by hand too, so M-a stops.
            t.pinned = true;
            assert_eq!(stage_of(&t, &r), Stage::Needs);
            t.pinned = false;
            t.by_hand = Some((Stage::Idle, Stage::Needs));
            assert_eq!(stage_of(&t, &r), Stage::Needs);
        }
    }

    #[test]
    fn a_waiting_tab_with_a_reminder_to_come_is_listed_with_reminders_hidden() {
        let r = rules();
        let mut t = tab(16, "retry docs", TabState::Idle);
        t.remind_at = Some(r.now_secs() + 3600);
        assert!(hidden_reminder(&t, &r));
        t.waits_on = vec![12];
        assert_eq!(stage_of(&t, &r), Stage::Waiting);
        assert!(!hidden_reminder(&t, &r));
    }

    #[test]
    fn a_held_layout_lets_a_tab_go_as_it_starts_or_stops_waiting() {
        let r = rules();
        let mut t = tab(14, "retry banner", TabState::Idle);
        let frozen = frozen_from(std::slice::from_ref(&t), &r);
        t.waits_on = vec![12];
        let stages = |t: &TabModel| -> Vec<Stage> {
            grouped(std::slice::from_ref(t), Some(&frozen), &r)
                .iter()
                .map(|g| g.stage)
                .collect()
        };
        assert_eq!(stages(&t), vec![Stage::Waiting]);
        let frozen = frozen_from(std::slice::from_ref(&t), &r);
        t.waits_on.clear();
        assert_eq!(
            grouped(std::slice::from_ref(&t), Some(&frozen), &r)[0].stage,
            Stage::Idle
        );
    }

    #[test]
    fn a_pin_or_a_reminder_wins_over_a_status_set_by_hand() {
        let r = rules();
        let mut t = tab(5, "x", TabState::Idle);
        t.by_hand = Some((Stage::Review, Stage::Idle));
        t.pinned = true;
        assert_eq!(stage_of(&t, &r), Stage::Flagged);
        t.pinned = false;
        t.remind_at = Some(r.now_secs() + 3600);
        assert_eq!(stage_of(&t, &r), Stage::Later);
    }

    #[test]
    fn a_tab_waiting_on_a_shell_is_monitoring_and_one_mid_turn_working() {
        let r = rules();
        let mut shell = tab(3, "tests", TabState::Background);
        shell.background = 1;
        shell.shells = 1;
        assert_eq!(stage_of(&shell, &r), Stage::Monitoring);
        assert_eq!(badge_state(&shell, &r), Badge::Monitor);
        assert_eq!(state_words(&shell, &r), "waiting on 1 shell");
        // A watch and two shells: both named.
        let mut both = shell.clone();
        both.background = 3;
        both.shells = 2;
        both.monitors = vec!["CI".into()];
        assert_eq!(stage_of(&both, &r), Stage::Monitoring);
        assert_eq!(
            state_words(&both, &r),
            "monitoring · CI · waiting on 2 shells"
        );
        // A background agent beside the shell is work of Claude's.
        let mut agent = shell.clone();
        agent.background = 2;
        assert_eq!(stage_of(&agent, &r), Stage::Working);
        assert_eq!(badge_state(&agent, &r), Badge::Background);
        // A turn under way over the same shell is working.
        let mut mid_turn = shell.clone();
        mid_turn.state = TabState::Working;
        assert_eq!(stage_of(&mid_turn, &r), Stage::Working);
        assert_eq!(badge_state(&mid_turn, &r), Badge::Working);
    }
}

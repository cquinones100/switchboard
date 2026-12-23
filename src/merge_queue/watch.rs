//! The watch of the default branch's full tests (`full`), one step at a
//! time as the trains are (`train`): each step looks once at the runs of
//! the workflow repos.json's `fullTests` names, keeping nothing but the
//! queue's file.
//!
//! The same workflow may run a few jobs on a push and all of them by the
//! hour, so a run counts only when it is full: a pass is one with no job
//! skipped, and a failure one that wasn't a push, or skipped none (a failed
//! job skips those that wait on it, so a skip alone doesn't say: a workflow
//! with a job waiting on its tests is watched by its scheduled runs, not its
//! pushes). The newest full run that ended decides, one run again by hand
//! included; one canceled says nothing, nor does one that tested nothing:
//! an hourly workflow may fail in the job that chooses the others, all
//! skipped, on a commit whose full run failed before, rather than test it
//! again. A failed build skipping the tests that wait on it looks the same,
//! so that is read so only of a workflow known to choose its jobs, by a run
//! that passed with some skipped.
//!
//! A failed run's failed jobs run once more first, so a test that fails now
//! and then stops nothing: passing then, the run counts as passed, its flaky
//! tests kept beside it. Failing again, it holds the queue at once
//! (`Broken`), and then an issue is filed on the repository, assigned to
//! you, with autopilot's label and priority 1, tried again on each step
//! until GitHub takes it. The issue carries `MARK`, by which one still open
//! from an earlier break, or from a step that ended before it was recorded,
//! is found and used again, a comment naming the new run. Its words are the
//! repository's own (tests, commits, PR numbers), never a PR's title, since
//! a Claude works from them.
//!
//! The fix is a PR closing that issue. The hold goes once one merges into
//! the default branch, however it was merged, or a newer full run passes; a
//! run from before the fix landed is not judged. The issue closed any other
//! way while it holds is opened again, since nothing else says what lands;
//! once a run passes with no PR open for it, it is closed. Gone on past, the
//! same failures hold nothing again until a full run passes.

use anyhow::Result;
use serde_json::{Value, json};

use super::full::{Again, Broken, Full, Passed, mended, named};
use super::train::{GitHub, Repo, SOURCE};
use crate::autopilot::issues;
use crate::integrations::github;

/// What the issue's body carries to be found by.
pub const MARK: &str = "<!-- switchboard: full tests -->";

/// How long a second try GitHub took may not have begun before it is asked
/// for again.
const BEGIN_MS: i64 = 10 * 60 * 1000;

/// How many runs GitHub lists at a time, and how many such pages are read
/// for the failure that runs testing nothing repeat.
const PAGE: usize = 50;
const PAGES: u32 = 4;

/// How many passed runs are asked whether the workflow chooses its jobs.
const ASKED: usize = 5;

/// The most tests and PRs an issue lists.
const LISTED: usize = 50;

/// One run of the workflow on the default branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Run {
    pub id: u64,
    pub attempt: u64,
    pub event: String,
    pub status: String,
    pub conclusion: String,
    pub commit: String,
    pub url: String,
    /// When it was made, and last changed (ms).
    pub created: i64,
    pub updated: i64,
}

impl Run {
    /// Whether it ended passing or failing; `None` while it runs, or for
    /// one that says nothing (canceled, skipped).
    fn ended(&self) -> Option<bool> {
        match (self.status.as_str(), self.conclusion.as_str()) {
            ("completed", "success") => Some(true),
            ("completed", "failure" | "timed_out" | "startup_failure") => Some(false),
            _ => None,
        }
    }
}

/// A job of a run's latest attempt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Job {
    pub id: u64,
    pub name: String,
    pub conclusion: String,
}

/// Whether every one of a run's jobs ran.
pub fn all_ran(jobs: &[Job]) -> bool {
    !jobs.is_empty() && ran(jobs) == jobs.len()
}

/// How many of a run's jobs weren't skipped.
fn ran(jobs: &[Job]) -> usize {
    jobs.iter().filter(|j| j.conclusion != "skipped").count()
}

/// An issue filed for an earlier break, still open.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Filed {
    pub number: u64,
    /// Its body names this break's run already.
    pub names_run: bool,
}

/// The PRs that close an issue: those open, and when one merged (ms).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fixes {
    pub open: Vec<u64>,
    pub merged: Option<i64>,
    /// The issue is closed.
    pub closed: bool,
}

/// What the watch asks of GitHub, apart so the tests can answer it.
#[allow(async_fn_in_trait)]
pub trait Main {
    /// The workflow's latest runs on `branch`.
    /// The branch's runs, `PAGE` at a time, the newest on page 1.
    async fn runs(&self, workflow: &str, branch: &str, page: u32) -> Result<Vec<Run>>;
    async fn run(&self, id: u64) -> Result<Run>;
    async fn jobs(&self, run: u64) -> Result<Vec<Job>>;
    /// The tests a failed job's log names; none when there is no log, or
    /// it names none.
    async fn failed_tests(&self, job: u64) -> Result<Vec<String>>;
    async fn run_again(&self, run: u64) -> Result<()>;
    /// What landed after `from` up to `to`, a Markdown link each.
    async fn landed(&self, from: &str, to: &str) -> Result<Vec<String>>;
    async fn filed(&self, run_url: &str) -> Result<Option<Filed>>;
    async fn file(&self, title: &str, body: &str, label: Option<&str>) -> Result<u64>;
    async fn comment(&self, issue: u64, body: &str) -> Result<()>;
    async fn reopen(&self, issue: u64) -> Result<()>;
    async fn close(&self, issue: u64) -> Result<()>;
    async fn fixes(&self, issue: u64, branch: &str) -> Result<Fixes>;
}

/// One step for the repository at `at`, whose issues autopilot takes by
/// `label`: what to tell you, once a break.
pub async fn step(
    at: &Repo,
    workflow: &str,
    label: Option<&str>,
    main: &impl Main,
    now: i64,
) -> Result<Option<String>> {
    // The runs are judged whatever the issue's lookup says, since a pass
    // ends the break too.
    let looked = fix_landed(at, main).await;
    second_try(at, main, now).await?;
    let judged = judge(at, workflow, main, now).await;
    let closed = close_passed(at, main).await;
    // A break is said and filed whatever else failed.
    let said = report(at, label, main).await?;
    match looked.and(judged).and(closed) {
        Err(e) if said.is_none() => Err(e),
        _ => Ok(said),
    }
}

/// Closes the issue of a break that a full run ended, so nobody is sent to
/// fix tests that pass.
async fn close_passed(at: &Repo, main: &impl Main) -> Result<()> {
    let full = super::read(&at.common).full;
    let (Some(issue), Some(passed)) = (full.close, full.passed) else {
        return Ok(());
    };
    match main.close(issue).await {
        Err(e) if crate::net::kind_of(&e) == Some(&crate::net::ErrorKind::NotFound) => {}
        Err(e) => return Err(e),
        Ok(()) => {
            let words = format!(
                "`{}`'s full tests pass again, on `{}`, so nothing waits on this.",
                at.branch,
                passed.commit.get(..9).unwrap_or(&passed.commit)
            );
            main.comment(issue, &words).await?;
        }
    }
    super::change(&at.common, |q| q.full.close = None)?;
    Ok(())
}

/// The PRs closing the break's issue looked at: the hold goes once one of
/// them merged.
async fn fix_landed(at: &Repo, main: &impl Main) -> Result<()> {
    let Some(broken) = super::read(&at.common).full.broken else {
        return Ok(());
    };
    let Some(issue) = broken.issue else {
        return Ok(());
    };
    let fixes = match main.fixes(issue, &at.branch).await {
        // Deleted: another is filed.
        Err(e) if crate::net::kind_of(&e) == Some(&crate::net::ErrorKind::NotFound) => {
            super::change(&at.common, |q| {
                if let Some(b) = q.full.broken.as_mut() {
                    (b.issue, b.fixes) = (None, Vec::new());
                }
            })?;
            return Ok(());
        }
        fixes => fixes?,
    };
    let landed = fixes.merged.is_some_and(|m| m > broken.at);
    if fixes.closed && !landed && !broken.went_on {
        main.reopen(issue).await?;
        let words = format!(
            "Opened again: `{}`'s full tests still fail, and until a PR closing this issue lands or they pass, the merge queue lands nothing else. \"Go on anyway\" in Switchboard's Landing view stops waiting for it.",
            at.branch
        );
        main.comment(issue, &words).await?;
    }
    super::change(&at.common, |q| {
        // One merged before the break (its issue opened again) fixed
        // another.
        if let Some(merged) = fixes.merged.filter(|m| *m > broken.at) {
            mended(q);
            q.full.since = merged;
            // A second try under way tests the branch without the fix.
            q.full.again = None;
        } else if let Some(b) = q.full.broken.as_mut() {
            b.fixes = fixes.open;
        }
    })?;
    Ok(())
}

/// The failed run's second try, once it ended.
async fn second_try(at: &Repo, main: &impl Main, now: i64) -> Result<()> {
    let full = super::read(&at.common).full;
    let Some(mut again) = full.again else {
        return Ok(());
    };
    let run = match main.run(again.run).await {
        Ok(run) => run,
        // Deleted: the next run says. Any other failure is asked again, as
        // a computer waking before its network is.
        Err(e) if crate::net::kind_of(&e) == Some(&crate::net::ErrorKind::NotFound) => {
            super::change(&at.common, |q| q.full.again = None)?;
            return Ok(());
        }
        Err(e) => return Err(e),
    };
    if again.since == 0 {
        if run.attempt == again.attempt {
            return try_again(at, main, &run, again.names, now).await;
        }
        // It runs again already: GitHub took a request whose answer was
        // lost, or someone asked by hand.
        again.since = now;
        super::change(&at.common, |q| q.full.again = Some(again.clone()))?;
    }
    if run.attempt == again.attempt {
        return match now - again.since > BEGIN_MS {
            true => try_again(at, main, &run, again.names, now).await,
            false => Ok(()),
        };
    }
    match run.ended() {
        Some(true) if all_ran(&main.jobs(run.id).await?) => passed(at, &run, again.names),
        // Only some of its jobs were chosen: it says nothing of the rest.
        Some(true) => {
            super::change(&at.common, |q| q.full.again = None)?;
            Ok(())
        }
        Some(false) => {
            let names = names_of(at, main, &main.jobs(run.id).await?).await?;
            if gone_on_past(full.broken.as_ref(), &names) {
                super::change(&at.common, |q| q.full.again = None)?;
                return Ok(());
            }
            broke(at, &run, names, None, now)
        }
        // Canceled.
        None if run.status == "completed" => {
            super::change(&at.common, |q| q.full.again = None)?;
            Ok(())
        }
        None => Ok(()),
    }
}

/// Whether you went on past every one of these failures since a full run
/// last passed.
fn gone_on_past(broken: Option<&Broken>, names: &[String]) -> bool {
    let past = broken.map(past).unwrap_or_default();
    !names.is_empty() && names.iter().all(|n| past.contains(n))
}

/// The failures gone on past, this break's own among them once it was.
fn past(broken: &Broken) -> Vec<String> {
    let mut past = broken.past.clone();
    if broken.went_on {
        past.extend(broken.names.iter().cloned());
    }
    past
}

/// Runs a failed run's failed jobs again, or, once GitHub has refused
/// `TRIES` times, takes the one failure as it is.
async fn try_again(
    at: &Repo,
    main: &impl Main,
    run: &Run,
    names: Vec<String>,
    now: i64,
) -> Result<()> {
    // Kept with the run judged before GitHub is asked, so a server ending
    // meanwhile asks again.
    super::change(&at.common, |q| {
        q.full.last = q.full.last.max(run.id);
        q.full.again = Some(Again {
            run: run.id,
            attempt: run.attempt,
            names: names.clone(),
            since: 0,
            refused: q.full.again.as_ref().map_or(0, |a| a.refused),
        });
    })?;
    let asked = main.run_again(run.id).await;
    let refused = super::change(&at.common, |q| {
        let Some(again) = q.full.again.as_mut() else {
            return 0;
        };
        match &asked {
            Ok(()) => again.since = now,
            Err(e) => again.refused += u32::from(github::refused(e)),
        }
        again.refused
    })?;
    match asked {
        Err(e) if refused >= super::TRIES => broke(at, run, names, Some(format!("{e:#}")), now),
        asked => asked,
    }
}

/// The newest full run that ended since the last one judged.
async fn judge(at: &Repo, workflow: &str, main: &impl Main, now: i64) -> Result<()> {
    let full = super::read(&at.common).full;
    if full.again.is_some() {
        return Ok(());
    }
    // The newest run judged, which failed, run again by hand since: asked
    // for by itself, since the runs after it may fill the list.
    if full.broken.is_some() {
        match main.run(full.last).await {
            Ok(run) if run.ended() == Some(true) && all_ran(&main.jobs(run.id).await?) => {
                return passed(at, &run, Vec::new());
            }
            Err(e) if crate::net::kind_of(&e) != Some(&crate::net::ErrorKind::NotFound) => {
                return Err(e);
            }
            _ => {}
        }
    }
    let mut tested_nothing = Vec::new();
    newest(at, workflow, main, now, &full, &mut tested_nothing).await?;
    // Only once what they repeat was looked for: a step that failed looks
    // from the start again.
    super::change(&at.common, |q| {
        let last = q.full.last;
        q.full
            .light
            .extend(tested_nothing.iter().filter(|id| **id > last));
    })?;
    Ok(())
}

/// Judges the newest full run not judged yet, passing over the others: those
/// that tested nothing go to `tested_nothing`.
async fn newest(
    at: &Repo,
    workflow: &str,
    main: &impl Main,
    now: i64,
    full: &Full,
    tested_nothing: &mut Vec<u64>,
) -> Result<()> {
    for page in 1..=PAGES {
        let mut runs = main.runs(workflow, &at.branch, page).await?;
        // Not by a page's length, since a fork's runs are left out of it.
        let nothing_older = runs.is_empty() || runs.iter().any(|r| r.id <= full.last);
        // Those judged already too: they may be all that shows it.
        let mut passes: Vec<Run> = runs
            .iter()
            .filter(|r| r.ended() == Some(true))
            .cloned()
            .collect();
        passes.sort_by_key(|r| std::cmp::Reverse(r.id));
        passes.truncate(ASKED);
        runs.retain(|r| {
            r.id > full.last
                && !full.light.contains(&r.id)
                && r.created >= full.since
                && r.ended().is_some()
        });
        runs.sort_by_key(|r| std::cmp::Reverse(r.id));
        let mut repeats = false;
        for (i, run) in runs.iter().enumerate() {
            let jobs = main.jobs(run.id).await?;
            let ok = run.ended() == Some(true);
            let only_chose = !ok && ran(&jobs) == 1 && jobs.len() > 1 && {
                full.chooses || chooses(at, main, &passes).await?
            };
            if only_chose {
                repeats = true;
                tested_nothing.push(run.id);
                continue;
            }
            if !(all_ran(&jobs) || (!ok && run.event != "push")) {
                super::change(&at.common, |q| {
                    q.full.light.push(run.id);
                    q.full.chooses |= ok;
                })?;
                continue;
            }
            if ok {
                return passed(at, run, Vec::new());
            }
            return failed(at, main, run, &jobs, &runs[i + 1..], now).await;
        }
        // The failure those runs repeat may be further back.
        if !repeats || nothing_older {
            break;
        }
    }
    Ok(())
}

/// Whether the workflow chooses which jobs a run has, as one that passed
/// with some skipped shows.
async fn chooses(at: &Repo, main: &impl Main, passes: &[Run]) -> Result<bool> {
    for run in passes {
        if !all_ran(&main.jobs(run.id).await?) {
            super::change(&at.common, |q| q.full.chooses = true)?;
            return Ok(true);
        }
    }
    Ok(false)
}

/// A full run failed, `older` being the runs before it not judged yet: its
/// failed jobs run again, unless the failure is known.
async fn failed(
    at: &Repo,
    main: &impl Main,
    run: &Run,
    jobs: &[Job],
    older: &[Run],
    now: i64,
) -> Result<()> {
    let names = names_of(at, main, jobs).await?;
    // One that passed since the last look ended any break before it, and is
    // what this failure is measured from.
    for pass in older.iter().filter(|r| r.ended() == Some(true)) {
        if all_ran(&main.jobs(pass.id).await?) {
            passed(at, pass, Vec::new())?;
            break;
        }
    }
    let full = super::read(&at.common).full;
    let known = full.holds().is_some() || gone_on_past(full.broken.as_ref(), &names);
    if known {
        return judged(at, run.id);
    }
    // Someone ran it again already.
    if run.attempt > 1 {
        return broke(at, run, names, None, now);
    }
    try_again(at, main, run, names, now).await
}

/// Full run `run` judged, the light ones before it no longer worth keeping.
fn judged(at: &Repo, run: u64) -> Result<()> {
    super::change(&at.common, |q| {
        q.full.last = q.full.last.max(run);
        let last = q.full.last;
        q.full.light.retain(|id| *id > last);
    })?;
    Ok(())
}

/// The full tests passed: nothing is held any more.
fn passed(at: &Repo, run: &Run, flaky: Vec<String>) -> Result<()> {
    judged(at, run.id)?;
    if !flaky.is_empty() {
        eprintln!(
            "merge queue: the full tests of {} passed on their second try ({}): {}",
            at.branch,
            run.url,
            flaky.join(", ")
        );
    }
    super::change(&at.common, |q| {
        q.full.again = None;
        // An open PR for the issue closes it as it lands.
        if let Some(broken) = q.full.broken.as_ref().filter(|b| b.fixes.is_empty()) {
            q.full.close = broken.issue.or(q.full.close);
        }
        mended(q);
        q.full.passed = Some(Passed {
            run: run.id,
            commit: run.commit.clone(),
            at: run.updated,
            flaky,
        });
    })?;
    Ok(())
}

/// The full tests failed twice: the queue and autopilot are held.
fn broke(
    at: &Repo,
    run: &Run,
    names: Vec<String>,
    refused: Option<String>,
    now: i64,
) -> Result<()> {
    judged(at, run.id)?;
    super::change(&at.common, |q| {
        q.full.again = None;
        q.full.broken = Some(Broken {
            past: q.full.broken.as_ref().map(past).unwrap_or_default(),
            run: run.id,
            attempt: run.attempt,
            commit: run.commit.clone(),
            url: run.url.clone(),
            names,
            refused,
            at: now,
            ..Broken::default()
        });
    })?;
    Ok(())
}

/// Files the break's issue while it has none, and says so once, whether
/// or not GitHub took it.
async fn report(at: &Repo, label: Option<&str>, main: &impl Main) -> Result<Option<String>> {
    let full = super::read(&at.common).full;
    let Some(broken) = full.holds() else {
        return Ok(None);
    };
    let filed = match broken.issue {
        Some(issue) => Ok(issue),
        None => file(at, label, main, broken, full.passed.as_ref()).await,
    };
    let first = super::change(&at.common, |q| {
        q.full.broken.as_mut().is_some_and(|b| {
            b.issue = filed.as_ref().ok().copied();
            !std::mem::replace(&mut b.told, true)
        })
    })?;
    if filed.is_ok() && full.close.is_some() {
        // Used again for this break.
        super::change(&at.common, |q| q.full.close = None)?;
    }
    let words = format!(
        "{}'s full tests failed{}: {}. Its merge queue is held and autopilot paused until {}.",
        at.branch,
        match &broken.refused {
            Some(why) => format!(", and GitHub refused to run them again ({why})"),
            None => " twice".into(),
        },
        named(&broken.names),
        match &filed {
            Ok(issue) => format!("a PR closing #{issue} lands"),
            Err(e) => format!("they pass (couldn't file an issue, trying again: {e:#})"),
        }
    );
    match filed {
        Err(e) if !first => Err(e),
        _ => Ok(first.then_some(words)),
    }
}

/// The issue for a break: one still open from before, told of this run, or
/// a new one.
async fn file(
    at: &Repo,
    label: Option<&str>,
    main: &impl Main,
    broken: &Broken,
    passed: Option<&Passed>,
) -> Result<u64> {
    let names = postable(at, &broken.names)?;
    if let Some(open) = main.filed(&broken.url).await? {
        if !open.names_run {
            let words = format!(
                "The full tests of `{}` failed again, on {} [this run]({}):\n\n{}",
                at.branch,
                match broken.refused.is_some() {
                    true => "the one try GitHub allowed of",
                    false => "both tries of",
                },
                broken.url,
                listed(&names)
            );
            main.comment(open.number, &words).await?;
        }
        return Ok(open.number);
    }
    let landed = match passed {
        Some(p) => main.landed(&p.commit, &broken.commit).await?,
        None => Vec::new(),
    };
    let title: String = format!("BUG: {}'s full tests fail: {}", at.branch, named(&names))
        .chars()
        .take(120)
        .collect();
    main.file(&title, &body(&at.branch, broken, &names, &landed), label)
        .await
}

/// The failed tests as an issue may name them: in Switchboard's clone,
/// those leak-check finds something in left out, as anything it posts
/// there is checked.
fn postable(at: &Repo, names: &[String]) -> Result<Vec<String>> {
    let clone = at.common.parent().unwrap_or(&at.common);
    if !crate::dev::is_switchboard_clone_remembered(clone) {
        return Ok(names.to_vec());
    }
    let words = crate::cmd::leak_check::read_words(&crate::cmd::leak_check::words_file())
        .map_err(anyhow::Error::msg)?;
    Ok(names
        .iter()
        .filter(|n| issues::leaks_in(std::slice::from_ref(n), &words).is_empty())
        .cloned()
        .collect())
}

/// Failed tests as a Markdown list, the ones past `LISTED` counted.
fn listed(names: &[String]) -> String {
    let mut lines: Vec<String> = names
        .iter()
        .take(LISTED)
        .map(|n| format!("- `{n}`"))
        .collect();
    if names.len() > LISTED {
        lines.push(format!("- {} more, in the run", names.len() - LISTED));
    }
    if lines.is_empty() {
        lines.push("- in the run's log".into());
    }
    lines.join("\n")
}

/// The issue's body, which is the plan autopilot's Claude works from.
fn body(branch: &str, broken: &Broken, names: &[String], landed: &[String]) -> String {
    let landed = match landed {
        [] => "What landed since they last passed isn't known.".to_string(),
        landed => format!("Landed since they last passed:\n\n{}", landed.join("\n")),
    };
    format!(
        "## Today\n\n\
         The full tests of `{branch}` fail: [this run]({url}) failed, and {again}. \
         Until the fix lands, or a later full run passes, Switchboard's merge queue lands no other PR and autopilot starts no other work.\n\n\
         Failed:\n\n{failed}\n\n{landed}\n\n\
         ## Change\n\n\
         Find what broke these tests, in the changes above first, and fix it.\n\n\
         ## Acceptance criteria\n\n\
         - The full tests pass on the fix, merged onto `{branch}` as it is.\n\n{MARK}\n",
        url = broken.url,
        again = match broken.refused.is_some() {
            true =>
                "GitHub refused to run its failed jobs once more, so a flaky test isn't ruled out",
            false => "so did its failed jobs run once more",
        },
        failed = listed(names),
    )
}

/// What failed in a run's jobs: each failed job's tests by its log, or the
/// job where its log names none. A break is known by these, so a log that
/// can't be read now is read again on the next step, the job named in its
/// place only after `TRIES`, since the hold can't wait on it for good.
async fn names_of(at: &Repo, main: &impl Main, jobs: &[Job]) -> Result<Vec<String>> {
    let mut out: Vec<String> = Vec::new();
    let failed = jobs
        .iter()
        .filter(|j| matches!(j.conclusion.as_str(), "failure" | "timed_out"));
    for job in failed {
        let mut names = match main.failed_tests(job.id).await {
            Ok(names) => names,
            Err(e) => {
                let unread = super::change(&at.common, |q| {
                    q.full.unread += 1;
                    q.full.unread
                })?;
                if unread < super::TRIES {
                    return Err(e);
                }
                Vec::new()
            }
        };
        if names.is_empty() {
            names.push(job.name.clone());
        }
        for name in names.iter().map(|n| plain(n)) {
            if !name.is_empty() && !out.contains(&name) {
                out.push(name);
            }
        }
    }
    super::change(&at.common, |q| q.full.unread = 0)?;
    Ok(out)
}

/// A name from a log with nothing in it but what a test's or a job's has,
/// since it goes in an issue a Claude reads.
fn plain(name: &str) -> String {
    name.chars()
        .filter(|c| c.is_ascii_alphanumeric() || " _:-./(),".contains(*c))
        .take(160)
        .collect::<String>()
        .trim()
        .to_string()
}

/// The PR a squash merge's subject ends with (`… (#12)`).
fn pr_of(subject: &str) -> Option<u64> {
    let (_, rest) = subject.trim_end().rsplit_once("(#")?;
    rest.strip_suffix(')')?.parse().ok()
}

fn text(v: &Value, at: &str) -> String {
    v.pointer(at)
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_string()
}

fn ms(v: &Value, at: &str) -> Option<i64> {
    let time: jiff::Timestamp = v.pointer(at)?.as_str()?.parse().ok()?;
    Some(time.as_millisecond())
}

fn list(v: &Value, key: &str) -> Vec<Value> {
    v.get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}

/// A run as GitHub gives it.
pub fn run_of(v: &Value) -> Run {
    let number = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or(0);
    Run {
        id: number("id"),
        attempt: number("run_attempt").max(1),
        event: text(v, "/event"),
        status: text(v, "/status"),
        conclusion: text(v, "/conclusion"),
        commit: text(v, "/head_sha"),
        url: text(v, "/html_url"),
        created: ms(v, "/created_at").unwrap_or(0),
        updated: ms(v, "/updated_at").unwrap_or(0),
    }
}

/// The runs of the repository's own `branch` in GitHub's answer: a PR's is
/// listed under its head branch's name, which a fork may call the same.
pub fn runs_of(answer: &Value, repo: &str) -> Vec<Run> {
    list(answer, "workflow_runs")
        .iter()
        .filter(|r| text(r, "/head_repository/full_name").eq_ignore_ascii_case(repo))
        .map(run_of)
        .filter(|r| !r.event.starts_with("pull_request"))
        .collect()
}

/// The PRs closing an issue in GitHub's answer, those of `repo` onto
/// `branch`.
fn fixes_of(answer: &Value, repo: &str, branch: &str) -> Fixes {
    let mut fixes = Fixes::default();
    let nodes = answer
        .pointer("/repository/issue/closedByPullRequestsReferences/nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    fixes.closed = text(answer, "/repository/issue/state") == "CLOSED";
    for pr in nodes {
        let ours = text(&pr, "/repository/nameWithOwner").eq_ignore_ascii_case(repo)
            && text(&pr, "/baseRefName") == branch;
        if !ours {
            continue;
        }
        match text(&pr, "/state").as_str() {
            "OPEN" => fixes.open.extend(pr.get("number").and_then(Value::as_u64)),
            "MERGED" => fixes.merged = fixes.merged.max(ms(&pr, "/mergedAt")),
            _ => {}
        }
    }
    fixes
}

const FIXES: &str = "query($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) { issue(number: $number) {
    state
    closedByPullRequestsReferences(first: 50, includeClosedPrs: true) {
      nodes { number state mergedAt baseRefName repository { nameWithOwner } }
    }
  } }
}";

impl GitHub {
    fn named(&self) -> Result<github::Repo> {
        github::parse_name_with_owner(&self.repo)
            .ok_or_else(|| anyhow::anyhow!("{} isn't a GitHub repository", self.repo))
    }

    /// The signed-in account's name.
    async fn me(&self) -> Result<String> {
        Ok(text(
            &github::rest("GET", "/user", None, SOURCE).await?,
            "/login",
        ))
    }
}

impl Main for GitHub {
    async fn runs(&self, workflow: &str, branch: &str, page: u32) -> Result<Vec<Run>> {
        let path = format!(
            "repos/{}/actions/workflows/{workflow}/runs?branch={}&per_page={PAGE}&page={page}",
            self.repo,
            crate::views::search::encode(branch)
        );
        Ok(runs_of(
            &github::rest("GET", &path, None, SOURCE).await?,
            &self.repo,
        ))
    }

    async fn run(&self, id: u64) -> Result<Run> {
        let path = format!("repos/{}/actions/runs/{id}", self.repo);
        Ok(run_of(&github::rest("GET", &path, None, SOURCE).await?))
    }

    async fn jobs(&self, run: u64) -> Result<Vec<Job>> {
        let path = format!(
            "repos/{}/actions/runs/{run}/jobs?filter=latest&per_page=100",
            self.repo
        );
        let answer = github::rest("GET", &path, None, SOURCE).await?;
        Ok(list(&answer, "jobs")
            .iter()
            .map(|j| Job {
                id: j.get("id").and_then(Value::as_u64).unwrap_or(0),
                name: text(j, "/name"),
                conclusion: text(j, "/conclusion"),
            })
            .collect())
    }

    async fn failed_tests(&self, job: u64) -> Result<Vec<String>> {
        let path = format!("repos/{}/actions/jobs/{job}/logs", self.repo);
        match github::rest("GET", &path, None, SOURCE).await {
            Ok(Value::String(log)) => Ok(crate::cmd::wait_ci::failing_tests(&log)
                .unwrap_or_default()
                .into_iter()
                .collect()),
            Err(e) if crate::net::kind_of(&e) != Some(&crate::net::ErrorKind::NotFound) => Err(e),
            _ => Ok(Vec::new()),
        }
    }

    async fn run_again(&self, run: u64) -> Result<()> {
        super::train::Forge::rerun(self, &run.to_string()).await
    }

    async fn landed(&self, from: &str, to: &str) -> Result<Vec<String>> {
        let path = format!("repos/{}/compare/{from}...{to}?per_page=100", self.repo);
        let answer = github::rest("GET", &path, None, SOURCE).await?;
        let link = |commit: &Value| {
            let message = text(commit, "/commit/message");
            let sha = text(commit, "/sha");
            let repo = &self.repo;
            match pr_of(message.lines().next().unwrap_or_default()) {
                Some(n) => format!("- [#{n}](https://github.com/{repo}/pull/{n})"),
                None => format!(
                    "- [{}](https://github.com/{repo}/commit/{sha})",
                    sha.get(..9).unwrap_or(&sha)
                ),
            }
        };
        let commits = list(&answer, "commits");
        let mut landed: Vec<String> = commits.iter().rev().take(LISTED).map(link).collect();
        let total = answer.get("total_commits").and_then(Value::as_u64);
        let left = total.unwrap_or(0).saturating_sub(landed.len() as u64);
        if left > 0 {
            landed.push(format!(
                "- {left} more, in [the comparison](https://github.com/{}/compare/{from}...{to})",
                self.repo
            ));
        }
        Ok(landed)
    }

    async fn filed(&self, run_url: &str) -> Result<Option<Filed>> {
        let path = format!(
            "repos/{}/issues?state=open&creator={}&per_page=100",
            self.repo,
            self.me().await?
        );
        let answer = github::rest("GET", &path, None, SOURCE).await?;
        Ok(answer
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| i.get("pull_request").is_none())
            .find(|i| text(i, "/body").contains(MARK))
            .map(|i| Filed {
                number: i.get("number").and_then(Value::as_u64).unwrap_or(0),
                names_run: text(i, "/body").contains(run_url),
            }))
    }

    async fn file(&self, title: &str, body: &str, label: Option<&str>) -> Result<u64> {
        let repo = self.named()?;
        issues::ensure_priority_label(&repo, 1).await?;
        let priority = issues::priority_label(1);
        let labels: Vec<&str> = label.into_iter().chain([priority.as_str()]).collect();
        let asked = json!({
            "title": title,
            "body": body,
            "labels": labels,
            "assignees": [self.me().await?],
        });
        let path = format!("repos/{}/issues", self.repo);
        let made = github::rest("POST", &path, Some(&asked), SOURCE).await?;
        made.get("number")
            .and_then(Value::as_u64)
            .ok_or_else(|| anyhow::anyhow!("GitHub's answer names no issue"))
    }

    async fn comment(&self, issue: u64, body: &str) -> Result<()> {
        let path = format!("repos/{}/issues/{issue}/comments", self.repo);
        github::rest("POST", &path, Some(&json!({ "body": body })), SOURCE).await?;
        Ok(())
    }

    async fn reopen(&self, issue: u64) -> Result<()> {
        let path = format!("repos/{}/issues/{issue}", self.repo);
        let open = json!({ "state": "open", "state_reason": "reopened" });
        github::rest("PATCH", &path, Some(&open), SOURCE).await?;
        Ok(())
    }

    async fn close(&self, issue: u64) -> Result<()> {
        let path = format!("repos/{}/issues/{issue}", self.repo);
        let done = json!({ "state": "closed", "state_reason": "completed" });
        github::rest("PATCH", &path, Some(&done), SOURCE).await?;
        Ok(())
    }

    async fn fixes(&self, issue: u64, branch: &str) -> Result<Fixes> {
        let repo = self.named()?;
        let asked = json!({ "owner": repo.owner, "name": repo.name, "number": issue });
        let answer = github::graphql(FIXES, asked, SOURCE).await?;
        Ok(fixes_of(&answer, &self.repo, branch))
    }
}

#[cfg(test)]
mod tests;

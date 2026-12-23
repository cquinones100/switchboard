//! The full tests of a repository's default branch, as the merge queue
//! keeps them in `pr.queue` beside its trains: when they last passed, and
//! the break that holds the queue and autopilot. The queue tests only what
//! it lands, so a repository whose PRs and trains run a few quick checks
//! runs its full tests on the default branch by themselves; repos.json's
//! `fullTests` names their workflow, `watch` looks at its runs, and this
//! module is what the rest of the workspace reads of them.
//!
//! The hold is apart from the queue's own (`Queue::held`), which any change
//! to the queue clears: this one goes only when the fix lands, a later full
//! run passes, or you choose "Go on anyway". It is in the queue's file, so a
//! server restarting keeps it.

use std::path::Path;

use serde::{Deserialize, Serialize};

use super::Queue;

/// How many failed tests a line names before it counts the rest.
const NAMED: usize = 2;

/// What is known of the default branch's full tests.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Full {
    /// The last full run that passed.
    pub passed: Option<Passed>,
    /// The newest full run judged: only a newer one says anything new.
    pub last: u64,
    /// The runs newer than it that weren't full (a job skipped), so each
    /// is asked about once.
    pub light: Vec<u64>,
    /// The workflow chooses which jobs a run has: one passed with some
    /// skipped.
    pub chooses: bool,
    /// The failed run whose failed jobs run once more.
    pub again: Option<Again>,
    /// The issue of a break a full run ended, still to be closed.
    pub close: Option<u64>,
    pub broken: Option<Broken>,
    /// How many times in a row a failed job's log couldn't be read.
    pub unread: u32,
    /// When the last fix landed (ms): a run from before it tested a
    /// default branch without it.
    pub since: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Passed {
    pub run: u64,
    pub commit: String,
    /// When it ended (ms).
    pub at: i64,
    /// What failed on its first try and passed on its second.
    pub flaky: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Again {
    pub run: u64,
    /// The attempt that failed: a higher one is the second try.
    pub attempt: u64,
    pub names: Vec<String>,
    /// When GitHub took it (ms); 0 until then.
    pub since: i64,
    /// How many times GitHub refused it.
    pub refused: u32,
}

/// A full run that failed on both tries.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Broken {
    pub run: u64,
    pub attempt: u64,
    pub commit: String,
    pub url: String,
    /// The tests that failed, or the jobs where a log names none.
    pub names: Vec<String>,
    /// GitHub's answer refusing the second try, when there was none.
    pub refused: Option<String>,
    /// When the hold began (ms).
    pub at: i64,
    /// The issue filed for it.
    pub issue: Option<u64>,
    /// The open PRs that close that issue, the only ones the queue lands.
    pub fixes: Vec<u64>,
    /// You were told of it.
    pub told: bool,
    /// You chose to go on: nothing is held for these failures.
    pub went_on: bool,
    /// What you went on past before this break, since no full run has
    /// passed in between.
    pub past: Vec<String>,
    /// Why the fix's own train stopped the whole queue (`Queue::held`), if
    /// it did, so that goes with this hold.
    pub stopped: Option<String>,
}

impl Full {
    /// The break that holds the queue and autopilot, if one does.
    pub fn holds(&self) -> Option<&Broken> {
        self.broken.as_ref().filter(|b| !b.went_on)
    }

    /// Whether something is under way that the next look may end.
    pub fn waiting(&self) -> bool {
        self.again.is_some() || self.broken.is_some()
    }

    /// Nothing known, as before a repository sets `fullTests`.
    pub fn is_empty(&self) -> bool {
        *self == Full::default()
    }
}

/// "Go on anyway": the hold taken off for this break, a later run failing
/// the same tests holding nothing until one passes. Whether there was one.
pub fn go_on(queue: &mut Queue) -> bool {
    if queue.full.holds().is_none() {
        return false;
    }
    start_again(queue);
    if let Some(broken) = queue.full.broken.as_mut() {
        broken.went_on = true;
    }
    true
}

/// Stops the whole queue, `why` kept with the break when the fix's own
/// train did (`of_the_fix`), so it goes with the hold.
pub fn stop(queue: &mut Queue, why: String, of_the_fix: bool) {
    if let Some(broken) = queue.full.broken.as_mut().filter(|_| of_the_fix) {
        broken.stopped = Some(why.clone());
    }
    queue.held = Some(why);
}

/// The break over: nothing is held for it.
pub fn mended(queue: &mut Queue) {
    start_again(queue);
    queue.full.broken = None;
}

/// Takes off what the fix's own train stopped the queue for, and nothing
/// it was stopped for since.
fn start_again(queue: &mut Queue) {
    let stopped = queue.full.broken.as_mut().and_then(|b| b.stopped.take());
    if stopped.is_some() && queue.held == stopped {
        queue.held = None;
    }
}

/// The failed tests in a few words: `one, two and 3 more`, each by the
/// last part of its path.
pub fn named(names: &[String]) -> String {
    let short = |n: &String| n.rsplit("::").next().unwrap_or(n).to_string();
    let shown: Vec<String> = names.iter().take(NAMED).map(short).collect();
    match names.len().saturating_sub(NAMED) {
        0 if shown.is_empty() => "a job".to_string(),
        0 => shown.join(" and "),
        more => format!("{} and {more} more", shown.join(", ")),
    }
}

/// The break in the repository at `dir` (its main clone), whose fix hasn't
/// landed, gone on past or not, for the restart onto its default branch. A small
/// file read.
pub fn broken_at(dir: &Path) -> Option<Broken> {
    super::read(&dir.join(".git")).full.broken
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn failures_are_named_by_their_last_part_and_counted_past_two() {
        let names = |list: &[&str]| list.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        assert_eq!(named(&names(&["phone::stops"])), "stops");
        assert_eq!(named(&names(&["a::one", "two"])), "one and two");
        assert_eq!(
            named(&names(&["one", "two", "c", "d"])),
            "one, two and 2 more"
        );
        assert_eq!(named(&[]), "a job");
    }

    #[test]
    fn going_on_takes_the_hold_off_and_keeps_the_failure() {
        let mut queue = Queue::default();
        assert!(!go_on(&mut queue), "nothing to go on past");
        queue.full.broken = Some(Broken::default());
        assert!(queue.full.holds().is_some());
        assert!(go_on(&mut queue));
        assert!(queue.full.holds().is_none() && queue.full.broken.is_some());
        assert!(!go_on(&mut queue), "once");
    }

    #[test]
    fn what_the_fix_s_train_stopped_goes_with_the_hold_and_another_stop_stays() {
        let stopped = |held: &str| Queue {
            held: Some(held.into()),
            full: Full {
                broken: Some(Broken {
                    stopped: Some("it ran too long".into()),
                    ..Broken::default()
                }),
                ..Full::default()
            },
            ..Queue::default()
        };
        let mut queue = stopped("it ran too long");
        go_on(&mut queue);
        assert_eq!(queue.held, None);
        let mut queue = stopped("couldn't push");
        mended(&mut queue);
        assert_eq!(queue.held.as_deref(), Some("couldn't push"));
    }
}

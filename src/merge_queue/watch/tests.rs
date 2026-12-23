//! The watch against a queue file of the test's own, GitHub played by
//! `Fake`: its runs, their jobs and the issues filed.

use std::cell::{Cell, RefCell};

use super::*;
use crate::merge_queue::{self, full};
use crate::tabs::git::tests::Scratch;

#[derive(Default)]
struct Fake {
    runs: RefCell<Vec<Run>>,
    /// The runs that skipped a job.
    light: RefCell<Vec<u64>>,
    /// The tests every failed job's log names.
    failing: RefCell<Vec<String>>,
    reruns: RefCell<Vec<u64>>,
    /// What GitHub answers a request to run a run again.
    rerun_fails: Cell<Option<u16>>,
    file_refused: Cell<bool>,
    open: RefCell<Option<Filed>>,
    issues: RefCell<Vec<(String, String, Option<String>)>>,
    comments: RefCell<Vec<(u64, String)>>,
    fixes: RefCell<Fixes>,
    offline: Cell<bool>,
    closed: RefCell<Vec<u64>>,
    /// No log can be read.
    unread: Cell<bool>,
    /// The issue was deleted.
    deleted: Cell<bool>,
}

fn gone(words: &str) -> anyhow::Error {
    crate::net::ServiceError::new(crate::net::ErrorKind::NotFound, "GitHub", words).into()
}

impl Main for Fake {
    async fn runs(&self, _workflow: &str, _branch: &str, page: u32) -> Result<Vec<Run>> {
        let mut runs = self.runs.borrow().clone();
        runs.sort_by_key(|r| std::cmp::Reverse(r.id));
        let before = PAGE * (page as usize - 1);
        // A fork's run is on the first page, which is left out of it.
        let page = runs.into_iter().skip(before).take(PAGE);
        Ok(page.filter(|r| r.event != "pull_request").collect())
    }

    async fn run(&self, id: u64) -> Result<Run> {
        if self.offline.get() {
            return Err(anyhow::anyhow!("no route to host"));
        }
        let runs = self.runs.borrow();
        let found = runs.iter().find(|r| r.id == id).cloned();
        found.ok_or_else(|| gone("Not Found"))
    }

    async fn jobs(&self, run: u64) -> Result<Vec<Job>> {
        let failed = self.run(run).await?.conclusion == "failure";
        let job = |id: u64, name: &str, conclusion: &str| Job {
            id,
            name: name.into(),
            conclusion: conclusion.into(),
        };
        let last = if self.light.borrow().contains(&run) {
            "skipped"
        } else {
            "success"
        };
        let tests = if failed { "failure" } else { "success" };
        Ok(vec![job(1, "Tests", tests), job(2, "Clippy", last)])
    }

    async fn failed_tests(&self, _job: u64) -> Result<Vec<String>> {
        if self.unread.get() {
            return Err(anyhow::anyhow!("GitHub answered 502"));
        }
        Ok(self.failing.borrow().clone())
    }

    async fn run_again(&self, run: u64) -> Result<()> {
        if self.offline.get() {
            return Err(anyhow::anyhow!("no route to host"));
        }
        if let Some(status) = self.rerun_fails.get() {
            let words = format!("GitHub answered {status}");
            return Err(crate::net::ServiceError::new(
                crate::net::ErrorKind::Failed,
                "GitHub",
                words,
            )
            .into());
        }
        self.reruns.borrow_mut().push(run);
        Ok(())
    }

    async fn landed(&self, _from: &str, _to: &str) -> Result<Vec<String>> {
        Ok(vec!["- [#8](https://github.com/me/r/pull/8)".into()])
    }

    async fn filed(&self, _run_url: &str) -> Result<Option<Filed>> {
        Ok(self.open.borrow().clone())
    }

    async fn file(&self, title: &str, body: &str, label: Option<&str>) -> Result<u64> {
        if self.file_refused.get() {
            return Err(anyhow::anyhow!("GitHub answered 502"));
        }
        self.issues
            .borrow_mut()
            .push((title.into(), body.into(), label.map(str::to_string)));
        *self.open.borrow_mut() = Some(Filed {
            number: 31,
            names_run: true,
        });
        Ok(31)
    }

    async fn comment(&self, issue: u64, body: &str) -> Result<()> {
        self.comments.borrow_mut().push((issue, body.into()));
        Ok(())
    }

    async fn reopen(&self, _issue: u64) -> Result<()> {
        self.fixes.borrow_mut().closed = false;
        Ok(())
    }

    async fn close(&self, issue: u64) -> Result<()> {
        self.closed.borrow_mut().push(issue);
        *self.open.borrow_mut() = None;
        Ok(())
    }

    async fn fixes(&self, _issue: u64, _branch: &str) -> Result<Fixes> {
        if self.deleted.get() {
            return Err(gone("Could not resolve to an Issue"));
        }
        Ok(self.fixes.borrow().clone())
    }
}

struct World {
    _scratch: Scratch,
    repo: Repo,
    fake: Fake,
    now: Cell<i64>,
}

impl World {
    fn new(name: &str) -> World {
        let scratch = Scratch::new(&format!("watch-{name}"));
        let common = scratch.0.join(".git");
        std::fs::create_dir_all(&common).unwrap();
        World {
            repo: Repo {
                common,
                branch: "main".into(),
                full_tests: Some("full.yml".into()),
            },
            fake: Fake {
                failing: RefCell::new(vec!["phone::stops".into()]),
                ..Fake::default()
            },
            now: Cell::new(1_000),
            _scratch: scratch,
        }
    }

    /// Run `id` as GitHub has it now.
    fn run(&self, id: u64, attempt: u64, conclusion: &str) {
        let mut runs = self.fake.runs.borrow_mut();
        runs.retain(|r| r.id != id);
        runs.push(Run {
            id,
            attempt,
            event: "schedule".into(),
            status: if conclusion.is_empty() {
                "in_progress"
            } else {
                "completed"
            }
            .into(),
            conclusion: conclusion.into(),
            commit: format!("c{id}"),
            url: format!("https://ci/{id}"),
            created: id as i64 * 100,
            updated: id as i64 * 100 + 50,
        });
    }

    fn look(&self) -> Option<String> {
        self.now.set(self.now.get() + 1_000);
        util_step(self).unwrap()
    }

    fn full(&self) -> Full {
        merge_queue::read(&self.repo.common).full
    }

    /// Run `id` failing on both tries.
    fn breaks(&self, id: u64) -> Option<String> {
        self.run(id, 1, "failure");
        assert_eq!(self.look(), None, "its failed jobs run again first");
        self.run(id, 2, "failure");
        self.look()
    }
}

fn util_step(w: &World) -> Result<Option<String>> {
    crate::util::block_on(step(
        &w.repo,
        "full.yml",
        Some("ready"),
        &w.fake,
        w.now.get(),
    ))
}

#[test]
fn a_run_failing_twice_holds_and_files_one_issue_and_says_so_once() {
    let w = World::new("twice");
    w.run(1, 1, "success");
    assert_eq!(w.look(), None);
    assert_eq!(w.full().passed.unwrap().run, 1);
    let said = w.breaks(2).unwrap();
    assert!(said.contains("stops") && said.contains("#31"), "{said}");
    assert_eq!(*w.fake.reruns.borrow(), [2]);
    let broken = w.full().holds().cloned().unwrap();
    assert_eq!((broken.run, broken.issue), (2, Some(31)));
    assert_eq!(broken.names, ["phone::stops"]);
    {
        let issues = w.fake.issues.borrow();
        let (title, body, label) = &issues[0];
        assert!(title.contains("stops"), "{title}");
        assert!(body.contains("- `phone::stops`") && body.contains("https://ci/2"));
        assert!(body.contains("/pull/8") && body.contains(MARK), "{body}");
        assert_eq!(label.as_deref(), Some("ready"));
    }
    // Looked at again, and a newer run failing while it is broken.
    assert_eq!(w.look(), None);
    w.run(3, 1, "failure");
    assert_eq!(w.look(), None);
    assert_eq!(w.fake.issues.borrow().len(), 1);
    assert_eq!(*w.fake.reruns.borrow(), [2]);
}

#[test]
fn a_second_try_that_passes_holds_nothing_and_keeps_what_was_flaky() {
    let w = World::new("flaky");
    w.run(2, 1, "failure");
    w.look();
    assert!(w.full().holds().is_none());
    w.run(2, 2, "");
    assert_eq!(w.look(), None, "still running");
    assert!(w.full().again.is_some());
    w.run(2, 2, "success");
    assert_eq!(w.look(), None);
    let full = w.full();
    assert!(full.broken.is_none() && full.again.is_none());
    assert_eq!(full.passed.unwrap().flaky, ["phone::stops"]);
    assert!(w.fake.issues.borrow().is_empty());
}

#[test]
fn a_run_that_skipped_a_job_or_was_canceled_says_nothing() {
    let w = World::new("light");
    w.breaks(2);
    w.fake.light.borrow_mut().push(3);
    w.run(3, 1, "success");
    w.run(4, 1, "cancelled");
    w.look();
    assert!(w.full().holds().is_some());
    assert_eq!(w.full().light, [3]);
    w.run(5, 1, "success");
    w.look();
    assert!(w.full().broken.is_none(), "a full one passing ends it");
    assert!(w.full().light.is_empty());
}

#[test]
fn a_push_s_quick_checks_failing_is_no_full_run() {
    let w = World::new("push");
    w.fake.light.borrow_mut().push(2);
    w.run(2, 1, "failure");
    w.fake.runs.borrow_mut()[0].event = "push".into();
    w.look();
    assert!(w.full().again.is_none());
}

#[test]
fn the_hold_goes_once_the_fix_lands_and_a_run_from_before_it_is_passed_over() {
    let w = World::new("fixed");
    w.breaks(2);
    w.fake.fixes.borrow_mut().open = vec![40];
    w.look();
    assert_eq!(w.full().holds().unwrap().fixes, [40]);
    let merged = w.now.get() + 500;
    *w.fake.fixes.borrow_mut() = Fixes {
        merged: Some(merged),
        ..Fixes::default()
    };
    // Made before the fix landed, ended failing after.
    w.run(5, 1, "failure");
    w.look();
    let full = w.full();
    assert!(full.broken.is_none() && full.again.is_none(), "{full:?}");
    assert_eq!(full.since, merged);
}

#[test]
fn a_second_try_from_before_the_fix_landed_holds_nothing_after_it() {
    let w = World::new("stale");
    w.breaks(2);
    merge_queue::change(&w.repo.common, full::go_on).unwrap();
    w.fake.failing.borrow_mut().push("notes::saves".into());
    w.run(3, 1, "failure");
    w.look();
    assert!(w.full().again.is_some());
    w.fake.fixes.borrow_mut().merged = Some(w.now.get());
    w.run(3, 2, "failure");
    assert_eq!(w.look(), None);
    assert!(w.full().broken.is_none() && w.full().again.is_none());
}

#[test]
fn a_second_try_whose_run_was_deleted_is_given_up_on_for_the_next_run() {
    let w = World::new("gone");
    w.run(2, 1, "failure");
    w.look();
    w.fake.runs.borrow_mut().clear();
    assert_eq!(w.look(), None);
    assert!(w.full().again.is_none());
    assert!(w.breaks(3).is_some());
}

#[test]
fn an_issue_github_refuses_is_filed_later_and_said_once() {
    let w = World::new("refused");
    w.fake.file_refused.set(true);
    let said = w.breaks(2).unwrap();
    assert!(said.contains("couldn't file an issue"), "{said}");
    assert!(w.full().holds().is_some(), "held all the same");
    assert!(util_step(&w).is_err());
    w.fake.file_refused.set(false);
    assert_eq!(w.look(), None);
    assert_eq!(w.full().broken.unwrap().issue, Some(31));
}

#[test]
fn an_issue_still_open_is_used_again_with_a_comment() {
    let w = World::new("again");
    *w.fake.open.borrow_mut() = Some(Filed {
        number: 12,
        names_run: false,
    });
    w.breaks(2);
    assert_eq!(w.full().broken.unwrap().issue, Some(12));
    assert!(w.fake.issues.borrow().is_empty());
    assert_eq!(w.fake.comments.borrow().len(), 1);
}

#[test]
fn gone_on_past_the_same_failures_hold_nothing_and_a_new_one_does() {
    let w = World::new("goon");
    w.breaks(2);
    merge_queue::change(&w.repo.common, full::go_on).unwrap();
    w.run(3, 1, "failure");
    w.look();
    assert!(w.full().again.is_none() && w.full().holds().is_none());
    w.fake.failing.borrow_mut().push("notes::saves".into());
    assert!(w.breaks(4).is_some());
    assert_eq!(w.full().holds().unwrap().run, 4);
}

#[test]
fn gone_on_past_a_flaky_failure_beside_the_known_one_holds_nothing() {
    let w = World::new("goonflaky");
    w.breaks(2);
    merge_queue::change(&w.repo.common, full::go_on).unwrap();
    w.fake.failing.borrow_mut().push("notes::saves".into());
    w.run(3, 1, "failure");
    w.look();
    assert!(
        w.full().again.is_some(),
        "a new failure gets its second try"
    );
    w.fake.failing.borrow_mut().pop();
    w.run(3, 2, "failure");
    assert_eq!(w.look(), None);
    assert!(w.full().holds().is_none() && w.full().again.is_none());
}

#[test]
fn a_log_that_can_t_be_read_is_read_again_and_names_its_job_only_after_three() {
    let w = World::new("unread");
    w.run(2, 1, "failure");
    w.look();
    w.run(2, 2, "failure");
    w.fake.unread.set(true);
    assert!(util_step(&w).is_err());
    w.fake.unread.set(false);
    assert!(w.look().is_some());
    assert_eq!(w.full().broken.unwrap().names, ["phone::stops"]);
    let w = World::new("neverread");
    w.fake.unread.set(true);
    w.run(2, 1, "failure");
    assert!(util_step(&w).is_err());
    assert!(util_step(&w).is_err());
    assert_eq!(w.look(), None);
    assert_eq!(w.full().again.unwrap().names, ["Tests"]);
}

#[test]
fn a_second_try_whose_answer_was_lost_is_waited_for() {
    let w = World::new("lost");
    w.fake.rerun_fails.set(Some(403));
    w.run(2, 1, "failure");
    assert!(util_step(&w).is_err());
    w.run(2, 2, "");
    for _ in 0..4 {
        assert_eq!(w.look(), None);
    }
    w.run(2, 2, "success");
    w.look();
    assert!(w.full().broken.is_none() && w.full().passed.is_some());
}

#[test]
fn the_newest_failed_run_run_again_by_hand_ends_the_break_and_an_older_one_doesnt() {
    let w = World::new("byhand");
    w.breaks(2);
    w.run(3, 1, "failure");
    w.look();
    w.run(2, 3, "success");
    w.look();
    assert!(w.full().holds().is_some(), "main has failed since");
    w.run(3, 2, "success");
    w.look();
    assert!(w.full().broken.is_none());
}

#[test]
fn an_issue_closed_while_it_holds_is_opened_again_and_not_once_gone_on_past() {
    let w = World::new("aside");
    w.breaks(2);
    w.fake.fixes.borrow_mut().closed = true;
    w.look();
    assert!(!w.fake.fixes.borrow().closed, "opened again");
    assert_eq!(w.fake.comments.borrow().len(), 1);
    merge_queue::change(&w.repo.common, full::go_on).unwrap();
    w.fake.fixes.borrow_mut().closed = true;
    w.look();
    assert!(w.fake.fixes.borrow().closed, "yours to close by then");
}

#[test]
fn a_run_failing_only_because_its_commit_failed_before_says_nothing() {
    let w = World::new("repeats");
    // A push's run passes with jobs skipped, so the workflow chooses them.
    w.run(1, 1, "success");
    w.fake.light.borrow_mut().push(1);
    w.look();
    w.breaks(2);
    // The next hour's run of the same commit, which tests nothing.
    let repeat = |id: u64| {
        w.run(id, 1, "failure");
        w.fake.light.borrow_mut().push(id);
        let mut runs = w.fake.runs.borrow_mut();
        runs.last_mut().unwrap().commit = "c2".into();
    };
    w.fake.failing.borrow_mut()[0] = "Choose the jobs".into();
    repeat(3);
    assert_eq!(w.look(), None);
    assert_eq!(w.full().last, 2, "the failure is still the newest judged");
    merge_queue::change(&w.repo.common, full::go_on).unwrap();
    repeat(4);
    assert_eq!(w.look(), None);
    assert!(w.full().holds().is_none() && w.full().again.is_none());
    w.run(2, 3, "success");
    w.look();
    assert!(w.full().broken.is_none(), "run again by hand");
}

#[test]
fn a_second_try_passing_with_a_job_skipped_is_no_full_pass() {
    let w = World::new("subset");
    w.breaks(2);
    merge_queue::change(&w.repo.common, full::go_on).unwrap();
    w.fake.failing.borrow_mut()[0] = "notes::saves".into();
    w.run(3, 1, "failure");
    w.fake.light.borrow_mut().push(3);
    w.look();
    assert_eq!(w.full().again.unwrap().run, 3);
    w.run(3, 2, "success");
    w.look();
    let full = w.full();
    assert!(full.broken.is_some_and(|b| b.went_on) && full.again.is_none());
    assert!(full.passed.is_none() && w.fake.closed.borrow().is_empty());
}

#[test]
fn every_failure_gone_on_past_stays_so_until_a_full_run_passes() {
    let w = World::new("twice");
    w.breaks(2);
    merge_queue::change(&w.repo.common, full::go_on).unwrap();
    w.fake.failing.borrow_mut()[0] = "notes::saves".into();
    assert!(w.breaks(3).is_some(), "another failure holds");
    merge_queue::change(&w.repo.common, full::go_on).unwrap();
    w.fake.failing.borrow_mut()[0] = "phone::stops".into();
    w.run(4, 1, "failure");
    assert_eq!(w.look(), None);
    assert!(w.full().again.is_none() && w.full().holds().is_none());
    w.run(5, 1, "success");
    w.look();
    assert!(w.breaks(6).is_some(), "a pass ends what was gone on past");
}

#[test]
fn a_repeat_is_known_though_the_first_look_began_at_the_failure() {
    let w = World::new("began");
    w.run(1, 1, "success");
    w.fake.light.borrow_mut().push(1);
    w.breaks(2);
    merge_queue::change(&w.repo.common, full::go_on).unwrap();
    w.fake.failing.borrow_mut()[0] = "Choose the jobs".into();
    w.run(3, 1, "failure");
    w.fake.light.borrow_mut().push(3);
    assert_eq!(w.look(), None);
    assert!(w.full().again.is_none(), "it tested nothing");
    assert_eq!(w.full().last, 2);
}

#[test]
fn a_failure_behind_pages_of_runs_repeating_it_is_found_and_ends_by_hand() {
    let w = World::new("pages");
    w.run(1, 1, "success");
    w.fake.light.borrow_mut().push(1);
    w.look();
    w.run(2, 2, "failure");
    for id in 3..70 {
        w.run(id, 1, "failure");
        w.fake.light.borrow_mut().push(id);
    }
    w.fake.runs.borrow_mut().last_mut().unwrap().event = "pull_request".into();
    // The log that names what failed can't be read at first.
    w.fake.unread.set(true);
    assert!(util_step(&w).is_err());
    w.fake.unread.set(false);
    assert!(w.look().is_some());
    assert_eq!(w.full().broken.unwrap().run, 2);
    assert_eq!(w.full().light.len(), 66, "each asked about once");
    w.run(2, 3, "success");
    w.look();
    assert!(w.full().broken.is_none(), "though it is on no first page");
}

#[test]
fn a_run_testing_nothing_with_no_failure_before_it_holds_nothing() {
    let w = World::new("nothing");
    w.run(1, 1, "success");
    w.run(2, 1, "failure");
    w.fake.light.borrow_mut().extend([1, 2]);
    assert_eq!(w.look(), None);
    assert!(w.full().again.is_none() && w.fake.reruns.borrow().is_empty());
}

#[test]
fn a_look_that_fails_long_after_the_second_try_began_is_made_again() {
    let w = World::new("woke");
    w.run(2, 1, "failure");
    w.look();
    w.run(2, 2, "failure");
    w.now.set(w.now.get() + 2 * BEGIN_MS);
    w.fake.offline.set(true);
    assert!(util_step(&w).is_err());
    w.fake.offline.set(false);
    assert!(w.look().is_some());
    assert!(w.full().holds().is_some());
}

#[test]
fn a_pass_closes_the_issue_no_pr_is_open_for() {
    let w = World::new("closes");
    w.breaks(2);
    w.run(3, 1, "success");
    w.look();
    assert_eq!(*w.fake.closed.borrow(), [31]);
    assert_eq!(w.full().close, None);
    let w = World::new("leaves");
    w.breaks(2);
    w.fake.fixes.borrow_mut().open = vec![40];
    w.look();
    w.run(3, 1, "success");
    w.look();
    assert!(w.fake.closed.borrow().is_empty(), "its PR closes it");
}

#[test]
fn a_pass_nobody_looked_at_before_a_failure_is_the_last_pass() {
    let w = World::new("unseen");
    w.breaks(2);
    w.run(3, 1, "success");
    w.run(4, 1, "failure");
    w.look();
    let full = w.full();
    assert_eq!(full.passed.unwrap().run, 3);
    assert!(full.broken.is_none(), "that pass ended the first break");
    assert_eq!(full.again.unwrap().run, 4);
}

#[test]
fn a_deleted_issue_is_filed_again_and_a_pass_still_ends_the_break() {
    let w = World::new("deleted");
    w.breaks(2);
    *w.fake.open.borrow_mut() = None;
    w.fake.deleted.set(true);
    assert_eq!(w.look(), None, "said already");
    assert_eq!(w.fake.issues.borrow().len(), 2);
    w.run(3, 1, "success");
    w.look();
    assert!(w.full().broken.is_none());
}

#[test]
fn a_second_try_github_keeps_refusing_leaves_the_failure_standing() {
    let w = World::new("norerun");
    w.fake.rerun_fails.set(Some(403));
    w.run(2, 1, "failure");
    assert!(util_step(&w).is_err());
    assert_eq!(w.full().last, 2, "kept with its second try");
    assert!(util_step(&w).is_err());
    let said = w.look().unwrap();
    assert!(
        said.contains("GitHub refused") && !said.contains("twice"),
        "{said}"
    );
    assert!(w.full().holds().is_some());
    let body = w.fake.issues.borrow()[0].1.clone();
    assert!(body.contains("a flaky test isn't ruled out"), "{body}");
}

#[test]
fn a_second_try_github_fails_at_is_asked_for_until_it_takes_it() {
    let w = World::new("outage");
    w.fake.rerun_fails.set(Some(502));
    w.run(2, 1, "failure");
    for _ in 0..2 * merge_queue::TRIES {
        assert!(util_step(&w).is_err());
    }
    assert!(w.full().holds().is_none());
    w.fake.rerun_fails.set(None);
    w.look();
    assert_eq!(*w.fake.reruns.borrow(), [2]);
}

#[test]
fn github_s_answers_are_read_for_this_repository_alone() {
    let run = |id: u64, event: &str, from: &str| {
        json!({ "id": id, "event": event, "head_repository": { "full_name": from },
                "created_at": "2026-01-01T00:00:00Z" })
    };
    let answer = json!({ "workflow_runs": [
        run(1, "schedule", "me/r"), run(2, "push", "them/r"), run(3, "pull_request", "me/r"),
    ] });
    let runs = runs_of(&answer, "me/r");
    assert_eq!(runs.iter().map(|r| r.id).collect::<Vec<_>>(), [1]);
    assert_eq!(runs[0].created, 1_767_225_600_000);
    let pr = |n: u64, state: &str, repo: &str, base: &str| {
        json!({ "number": n, "state": state, "baseRefName": base, "mergedAt": "2026-01-01T00:00:00Z",
                "repository": { "nameWithOwner": repo } })
    };
    let answer = json!({ "repository": { "issue": { "state": "CLOSED", "closedByPullRequestsReferences": { "nodes": [
        pr(5, "OPEN", "me/r", "main"), pr(6, "OPEN", "them/r", "main"),
        pr(7, "MERGED", "me/r", "next"), pr(8, "CLOSED", "me/r", "main"),
    ] } } } });
    let fixes = fixes_of(&answer, "me/r", "main");
    assert_eq!(fixes.open, [5]);
    assert_eq!(fixes.merged, None);
    assert!(fixes.closed);
}

#[test]
fn a_name_from_a_log_and_a_squash_s_pr_are_read_plainly() {
    assert_eq!(plain("a::b `x` <!-- c\u{1b}"), "a::b x -- c");
    assert_eq!(pr_of("Fix it (#12345)"), Some(12345));
    assert_eq!(pr_of("Fix #12345"), None);
}

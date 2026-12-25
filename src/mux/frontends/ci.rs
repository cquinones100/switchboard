//! The CI view's runs, and a failed check's log: a run says which checks
//! failed and why in a line each, and the step of a log that failed is asked
//! for by itself (`Wanted::CheckLog`), since every run's would make the view
//! too much to send at each change.

use serde_json::Value;
use switchboard_protocol as wire;
use switchboard_protocol::server::Reply;
use switchboard_protocol::state as is;

use super::limits::Audience;
use crate::items::Item;
use crate::mission::history;
use crate::mission::views::{ci_check_key, ci_checks};
use crate::mux::server::Server;
use crate::sources::{self, Sources};

fn words(value: &Value) -> Option<String> {
    let words = value.as_str().filter(|w| !w.is_empty());
    words.map(str::to_string)
}

/// The run an item of the CI view is, none for any other item.
pub(super) fn run_of(item: &Item) -> Option<is::CiRun> {
    let ci = item.data.get("ci")?;
    let count = |of: &str| u32::try_from(ci[of].as_u64()?).ok();
    let several = ci["prs"].as_array().into_iter().flatten();
    let its_own = ci["number"].as_u64().filter(|n| *n > 0);
    Some(is::CiRun {
        repository: words(&ci["repo"])?,
        branch: words(&ci["branch"]).unwrap_or_default(),
        prs: its_own
            .into_iter()
            .chain(several.filter_map(Value::as_u64))
            .collect(),
        checks: count("passed").map(|passed| is::CheckCounts {
            passed,
            failed: count("failed").unwrap_or_default(),
            running: count("running").unwrap_or_default(),
        }),
        took: ci["secs"].as_u64(),
        since: ci["since"].as_i64(),
        landing: words(&ci["landing"]),
        failed: ci_checks(item)
            .into_iter()
            .map(|check| is::FailedCheck {
                id: ci_check_key(check),
                name: words(&check["name"]).unwrap_or_else(|| "check".into()),
                url: words(&check["url"]),
                job: words(&check["job"]),
                took: check["secs"].as_u64(),
                why: words(&check["why"]),
            })
            .collect(),
    })
}

fn log_of(items: &[Item], id: &wire::ItemId, check: &str) -> Result<is::CheckLog, String> {
    let item = items.iter().find(|i| history::own_id(i) == id.0);
    let failed = item.map(ci_checks).unwrap_or_default();
    let found = failed.into_iter().find(|c| ci_check_key(c) == check);
    let found = found.ok_or("That check isn't failing now.")?;
    let step = &found["step"];
    let Some(lines) = step["lines"].as_array() else {
        return Err(if found["job"].is_string() {
            "Its log hasn't been read.".into()
        } else {
            "Not a GitHub Actions job, so there is no log to read here. Its page has it.".into()
        });
    };
    let number = |of: &str| u32::try_from(step[of].as_u64()?).ok();
    Ok(is::CheckLog {
        item: id.clone(),
        check: check.to_string(),
        step: words(&step["name"]).unwrap_or_default(),
        first: number("first").unwrap_or(1),
        lines: lines
            .iter()
            .map(|line| line.as_str().unwrap_or_default().to_string())
            .collect(),
        why_at: number("whyAt"),
    })
}

impl Server {
    pub(super) fn check_log(
        &self,
        audience: Audience,
        item: &wire::ItemId,
        check: &str,
    ) -> Result<Option<Reply>, String> {
        if audience == Audience::Phone {
            return Err("The phone isn't sent that.".into());
        }
        let view = self.part::<Sources>().view(sources::CI);
        let items = view.map_or(&[][..], |view| &view.items);
        log_of(items, item, check).map(|log| Some(Reply::CheckLog { log }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn failing() -> Item {
        Item::new("https://github.com/acme/web/pull/41", "#41 Retry").data(json!({ "ci": {
            "number": 41, "repo": "acme/web", "branch": "retry", "state": "failing",
            "failed": 2, "running": 0, "passed": 7, "total": 9, "secs": 252,
            "checks": [
                { "name": "test", "url": "https://x/job/7", "job": "7", "secs": 238, "why": "left: 41",
                  "step": { "name": "cargo test", "first": 1188, "lines": ["running", "left: 41"], "whyAt": 1 } },
                { "name": "deploy", "url": "https://ci.example/2", "job": null },
                { "name": "lint", "url": "https://x/job/8", "job": "8" },
            ],
        } }))
    }

    #[test]
    fn a_run_says_which_checks_failed_and_how_long_each_took() {
        let run = run_of(&failing()).unwrap();
        assert_eq!((run.repository.as_str(), run.prs), ("acme/web", vec![41]));
        assert_eq!((run.took, run.since), (Some(252), None));
        assert_eq!(run.checks.map(|c| (c.failed, c.passed)), Some((2, 7)));
        let test = &run.failed[0];
        assert_eq!((test.name.as_str(), test.took), ("test", Some(238)));
        assert_eq!(test.why.as_deref(), Some("left: 41"));
        assert_eq!(run.failed[1].job, None);
        assert_eq!(run_of(&Item::new("a", "A ticket")), None);
    }

    #[test]
    fn a_trains_run_names_its_prs_and_counts_no_checks() {
        let train = Item::new("train", "train 3 #40 + #19").data(json!({ "ci": {
            "number": 0, "repo": "acme/web", "branch": "ci/train-3", "state": "running",
            "train": true, "prs": [40, 19], "since": 1790000000000_i64, "landing": "Merge queue",
        } }));
        let run = run_of(&train).unwrap();
        assert_eq!((run.prs, run.checks), (vec![40, 19], None));
        assert_eq!(run.since, Some(1790000000000));
    }

    #[test]
    fn a_failed_checks_log_is_its_failing_step_or_why_there_is_none() {
        let items = [failing()];
        let id = wire::ItemId(items[0].id.clone());
        let checks = run_of(&items[0]).unwrap().failed;
        let log = |at: usize| log_of(&items, &id, &checks[at].id);
        let read = log(0).unwrap();
        assert_eq!((read.step.as_str(), read.first), ("cargo test", 1188));
        assert_eq!(read.why_at, Some(1));
        assert!(log(1).unwrap_err().starts_with("Not a GitHub Actions job"));
        assert_eq!(log(2).unwrap_err(), "Its log hasn't been read.");
        assert!(log_of(&items, &id, "gone").is_err());
    }
}

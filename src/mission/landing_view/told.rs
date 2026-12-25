//! What the Landing view holds beyond its items, as the core protocol gives
//! it (`ViewHolds::Landing`): each repository's trains with their CI, and
//! where each PR stands on its way, from the data its rows are drawn from,
//! so a frontend that draws no stage cells (board 259) says the same.

use serde_json::Value;
use switchboard_protocol::state as is;
use switchboard_protocol::{ItemId, TabId as Tab};

use super::{Stage, StageCell, stages_of, text, way_of};
use crate::items::Item;
use crate::mission::views;
use crate::mux::TabId;
use crate::repos::Way;
use crate::sources::landing::train_name;

/// The view's repositories, each in the order its items are listed.
pub(crate) fn repositories(items: &[Item], now_ms: i64) -> Vec<is::LandingRepository> {
    let mut all: Vec<is::LandingRepository> = Vec::new();
    // Who is before a PR in its train, for what it waits on.
    let mut before: Option<u64> = None;
    for item in items {
        if views::is_header(item) {
            before = None;
            all.push(is::LandingRepository {
                name: text(&item.data, "/name").to_string(),
                way: way_of(item).map(Way::label).unwrap_or_default().into(),
                note: said(text(&item.data, "/note")),
                trains: Vec::new(),
            });
            continue;
        }
        let Some(repository) = all.last_mut() else {
            continue;
        };
        let train = train_of(item);
        // One merged is a box of its own, with when it did.
        let is_same = item.data["landed"].is_null()
            && repository
                .trains
                .last()
                .is_some_and(|t| t.name == train.name);
        if !is_same {
            before = None;
            repository.trains.push(train);
        }
        if let Some(last) = repository.trains.last_mut() {
            last.items.push(told(item, before, now_ms));
        }
        before = number(item);
    }
    all
}

/// The view's line: how many land, and on which trains.
pub(crate) fn line(repositories: &[is::LandingRepository]) -> Option<String> {
    let trains = || repositories.iter().flat_map(|r| &r.trains);
    let landing = trains().flat_map(|t| &t.items);
    let landing = landing.filter(|i| i.number.is_some()).count();
    let under = trains().filter(|t| t.since.is_some() && t.state == is::ItemState::Landing);
    let under = under.map(|t| {
        let next = if t.on.is_some() { " next" } else { "" };
        format!(
            "{} testing{next} on {}",
            t.items.len(),
            t.name.to_lowercase()
        )
    });
    let words: Vec<String> = std::iter::once(format!("{landing} landing"))
        .chain(under)
        .collect();
    (landing > 0).then(|| words.join(" · "))
}

fn said(words: &str) -> Option<String> {
    (!words.is_empty()).then(|| words.to_string())
}

fn capital(words: &str) -> String {
    let mut chars = words.chars();
    let first = chars.next().map(|c| c.to_uppercase().to_string());
    first.unwrap_or_default() + chars.as_str()
}

fn small(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// What a row holds of the PR it is, whichever way it lands.
fn held(item: &Item) -> &Value {
    let ways = ["prqueue", "queue", "landed"].map(|k| &item.data[k]);
    ways.into_iter()
        .find(|v| v.is_object())
        .unwrap_or(&Value::Null)
}

fn number(item: &Item) -> Option<u64> {
    held(item)["number"].as_u64()
}

/// A row's title without the place and the number before it.
fn name(item: &Item) -> &str {
    let Some(number) = number(item) else {
        return &item.title;
    };
    let named = item.title.split_once(&format!("#{number} "));
    named.map_or(item.title.as_str(), |(_, name)| name)
}

fn counts(checks: &Value) -> Option<is::CheckCounts> {
    let of = |k: &str| small(checks[k].as_u64().unwrap_or_default());
    checks.is_object().then(|| is::CheckCounts {
        passed: of("passed"),
        failed: of("failed"),
        running: of("running"),
    })
}

/// The train a row is in, with nothing in it yet.
fn train_of(item: &Item) -> is::Train {
    let empty = |name: &str, state| is::Train {
        name: name.into(),
        state,
        checks: None,
        since: None,
        on: None,
        items: Vec::new(),
    };
    let queued = &item.data["prqueue"];
    if let Some(train) = queued["train"].as_str() {
        return is::Train {
            checks: counts(&queued["ci"]["checks"]),
            since: queued["ci"]["since"].as_i64().filter(|at| *at > 0),
            on: queued["on"].as_str().map(train_name),
            ..empty(&capital(&train_name(train)), is::ItemState::Landing)
        };
    }
    if queued.is_object() {
        return empty("Waiting", is::ItemState::Idle);
    }
    if item.data["queue"].is_object() {
        return is::Train {
            // The one at its head merges first.
            checks: counts(&item.data["queue"]["checks"]),
            ..empty("In the queue", is::ItemState::Landing)
        };
    }
    if item.data["landed"].is_object() {
        return is::Train {
            since: item.time,
            ..empty("Merged", is::ItemState::Passed)
        };
    }
    empty("Full tests failed", is::ItemState::Failed)
}

fn told(item: &Item, before: Option<u64>, now_ms: i64) -> is::LandingItem {
    let of = held(item);
    let place = of["order"].as_u64().or(of["position"].as_u64());
    let tab = of["tab"].as_str().and_then(|t| t.parse::<TabId>().ok());
    let (waits_on, stands, says) = if item.data["prqueue"].is_object() {
        in_our_queue(of, before)
    } else if item.data["queue"].is_object() {
        in_githubs(of)
    } else if of.is_object() {
        merged(of)
    } else {
        (
            String::new(),
            "Full tests failed".into(),
            capital(&item.detail),
        )
    };
    is::LandingItem {
        item: ItemId(item.id.clone()),
        title: name(item).to_string(),
        number: number(item).map(small),
        place: place.filter(|p| *p > 0).map(small),
        tab: tab.map(|t| Tab(t.0)),
        author: said(text(of, "/author")),
        waits_on,
        stands,
        says,
        steps: steps(item, now_ms),
    }
}

type Words = (String, String, String);

/// How a train's CI stands by its counts.
enum Ci {
    Running,
    Passed,
    Failed,
}

impl Ci {
    fn of(queued: &Value) -> Ci {
        match counts(&queued["ci"]["checks"]) {
            Some(c) if c.failed > 0 => Ci::Failed,
            Some(c) if c.passed > 0 && c.running == 0 => Ci::Passed,
            _ => Ci::Running,
        }
    }
}

fn in_our_queue(q: &Value, before: Option<u64>) -> Words {
    let is_so = |k: &str| q[k].as_bool() == Some(true);
    let train = q["train"].as_str().map(train_name);
    let ahead = before.map(|n| format!("PR {n}, ahead of it"));
    let Some(train) = train else {
        let (waits_on, says) = if is_so("held") {
            (
                "The queue, stopped",
                "The queue is stopped until something in it changes.",
            )
        } else if is_so("waitsForFix") {
            (
                "The full tests' fix",
                "Waits for the full tests to be fixed.",
            )
        } else {
            ("Its turn on a train", "Waits for its turn on a train.")
        };
        return (waits_on.into(), "Waiting".into(), says.into());
    };
    let under = numbered(&q["under"]);
    let on_top = under
        .map(|prs| format!(", on top of {prs}"))
        .unwrap_or_default();
    if let Some(on) = q["on"].as_str().map(train_name) {
        // Its own CI is judged only once the train under it has merged.
        let (waits_on, stands, says) = match Ci::of(q) {
            Ci::Running => (
                format!("Its CI, then {on}"),
                "Testing next",
                format!(
                    "Testing on {train}{on_top}. Merges once its CI passes and {on} has merged."
                ),
            ),
            Ci::Passed => (
                format!("{}, to merge", capital(&on)),
                "Merging next",
                format!("Its CI passed on {train}{on_top}. Merges once {on} has merged."),
            ),
            Ci::Failed => (
                format!("{}, to merge", capital(&on)),
                "Check failed",
                format!(
                    "A check failed on {train}{on_top}. What becomes of it is decided once {on} has merged."
                ),
            ),
        };
        return (ahead.unwrap_or(waits_on), stands.into(), says);
    }
    // The fix of a default branch's full tests rides on them alone.
    let is_full = q["ci"]["full"].as_bool() == Some(true);
    let failures = q["mergeFailures"].as_u64().unwrap_or_default();
    let (stands, says) = if is_so("passed") && failures > 0 {
        let times = if failures == 1 {
            "once"
        } else {
            "more than once"
        };
        (
            "Not merged",
            format!("Its CI passed on {train}, and merging it failed {times}. It is tried again."),
        )
    } else if is_so("passed") {
        (
            "Merging next",
            format!("Its CI passed on {train}{on_top}. Merges once the next look agrees."),
        )
    } else if is_so("rerun") {
        (
            "Testing again",
            format!("Running the failed jobs of {train} again{on_top}. Merges once they pass."),
        )
    } else if is_full {
        (
            "Testing",
            format!("Running the full tests on {train}{on_top}. Merges once they pass."),
        )
    } else {
        (
            "Testing",
            format!("Testing on {train}{on_top}. Merges once its CI passes."),
        )
    };
    let waits_on = ahead.unwrap_or_else(|| {
        if is_so("passed") {
            "Its merge"
        } else if is_full {
            "The full tests"
        } else {
            "Its train's CI"
        }
        .into()
    });
    (waits_on, stands.into(), says)
}

/// `PRs 2040, 219 and 2019`.
fn numbered(prs: &Value) -> Option<String> {
    let prs = prs.as_array()?;
    let mut numbers: Vec<String> = prs
        .iter()
        .filter_map(Value::as_u64)
        .map(|n| n.to_string())
        .collect();
    let last = numbers.pop()?;
    Some(match numbers.as_slice() {
        [] => format!("PR {last}"),
        rest => format!("PRs {} and {last}", rest.join(", ")),
    })
}

fn in_githubs(q: &Value) -> Words {
    let ahead = q["position"].as_u64().unwrap_or(1).saturating_sub(1);
    let (stands, waits_on, says) = match q["state"].as_str().unwrap_or_default() {
        "AWAITING_CHECKS" => ("Testing", "Its CI", "GitHub's queue is running its checks."),
        "MERGEABLE" => (
            "Ready to merge",
            "Its merge",
            "Its checks passed in GitHub's queue.",
        ),
        "UNMERGEABLE" => (
            "Can't merge",
            "A fix, to merge",
            "GitHub says it can't merge as it is.",
        ),
        "LOCKED" => ("Merging", "Its merge", "GitHub is merging it."),
        _ => (
            "Queued",
            "Its turn",
            "Waits for its turn in GitHub's queue.",
        ),
    };
    let waits_on = match ahead {
        _ if stands == "Can't merge" => waits_on.into(),
        0 => waits_on.into(),
        1 => "1 PR ahead".to_string(),
        n => format!("{n} PRs ahead"),
    };
    let eta = said(text(q, "/eta")).map(|e| format!(" {}.", capital(&e)));
    (
        waits_on,
        stands.into(),
        says.to_string() + &eta.unwrap_or_default(),
    )
}

fn merged(landed: &Value) -> Words {
    let (waits_on, says) = if landed["cleaning"].as_bool() == Some(true) {
        ("Cleaning up", "Merged. Its worktree is being cleaned up.")
    } else {
        (
            "Its worktree, still there",
            "Merged. Its worktree is still there.",
        )
    };
    (waits_on.into(), "Merged".into(), says.into())
}

/// Its stage cells, each named by its column.
fn steps(item: &Item, now_ms: i64) -> Vec<is::LandingStep> {
    let queued = &item.data["prqueue"];
    let way = if queued.is_object() {
        Some(Way::SwitchboardQueue)
    } else if item.data["queue"].is_object() {
        Some(Way::GithubQueue)
    } else {
        item.data["landed"]["way"].as_str().and_then(Way::parse)
    };
    let names = way.map_or(&[][..], Way::columns);
    let cells = stages_of(item, now_ms);
    // One the workspace can't know of says nothing.
    let known = names.iter().zip(&cells).filter(|(_, c)| c.label != "—");
    let steps = known.map(|(name, cell)| {
        let is_done_queuing =
            *name == "queued" && cell.stage == Stage::Done && item.data["landed"].is_null();
        is::LandingStep {
            name: capital(name),
            state: match cell.stage {
                Stage::Done => is::StepState::Done,
                Stage::Running | Stage::Queued => is::StepState::Now,
                Stage::Waiting => is::StepState::ToCome,
                Stage::Failed => is::StepState::Failed,
                Stage::Asks => is::StepState::NeedsYou,
            },
            line: match *name {
                "review" => review_line(cell),
                "train" => train_line(queued, cell),
                _ => cell_line(cell),
            },
            at: item.time.filter(|_| is_done_queuing),
        }
    });
    steps.collect()
}

fn review_line(cell: &StageCell) -> String {
    match cell_line(cell) {
        words if words.ends_with(" clean") => words + " rounds",
        words => words,
    }
}

/// `4, CI running`: which train, and how it goes.
fn train_line(queued: &Value, cell: &StageCell) -> String {
    let Some(train) = queued["train"].as_str().map(train_name) else {
        return cell_line(cell);
    };
    let goes = match cell.label.as_str() {
        "testing" if queued["ci"]["full"] == true => "full tests running",
        "testing" | "next" => match Ci::of(queued) {
            Ci::Running => "CI running",
            Ci::Passed => "CI passed",
            Ci::Failed => "a check failed",
        },
        "rerunning" => "its failed jobs again",
        "✓ passed" => "CI passed",
        other => other,
    };
    format!("{}, {goes}", train.trim_start_matches("train "))
}

/// A cell's words with no mark, none for one still to come.
fn cell_line(cell: &StageCell) -> String {
    let label = cell
        .label
        .trim_start_matches(['✓', '✕', ' '])
        .trim_end_matches('…');
    let label = if label == "waiting" { "" } else { label };
    let words = [label, cell.note.as_str()]
        .into_iter()
        .filter(|w| !w.is_empty());
    words.collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn header(way: Way, name: &str) -> Item {
        Item::new(format!("header:{name}"), name)
            .data(json!({ "header": true, "way": way.key(), "name": name, "note": "" }))
    }

    fn in_queue(number: u64, order: u64, more: Value) -> Item {
        let mut q = json!({ "number": number, "order": order, "place": order, "tab": null });
        let more = more.as_object().unwrap().clone();
        q.as_object_mut().unwrap().extend(more);
        let mut item = Item::new(format!("q{number}"), format!("{order}. #{number} work"));
        item.time = Some(7);
        item.data(json!({ "prqueue": q }))
    }

    #[test]
    fn each_train_holds_its_prs_with_what_each_waits_on() {
        let ci = json!({ "since": 5, "checks": { "passed": 3, "failed": 0, "running": 3 } });
        let first = json!({ "train": "ci/train-3", "testing": true, "ci": ci, "under": [] });
        let second = json!({ "train": "ci/train-3", "testing": true, "ci": ci, "under": [2040] });
        let next = json!({ "train": "ci/train-4", "on": "ci/train-3", "next": true,
            "ci": { "since": 6, "checks": null }, "under": [2040, 219], "tab": "@9",
            "record": { "review": { "clean_rounds": 2 } } });
        let items = [
            header(Way::SwitchboardQueue, "acme/web"),
            in_queue(2040, 1, first),
            in_queue(219, 2, second),
            in_queue(2019, 3, next),
            in_queue(2031, 4, json!({})),
        ];
        let all = repositories(&items, 60_000);
        assert_eq!(
            (all.len(), all[0].way.as_str()),
            (1, "Switchboard's merge queue")
        );
        let trains = &all[0].trains;
        let names: Vec<&str> = trains.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["Train 3", "Train 4", "Waiting"]);
        let checks = trains[0].checks.unwrap();
        assert_eq!(
            (checks.passed, checks.running, trains[0].since),
            (3, 3, Some(5))
        );
        assert_eq!(
            (trains[1].checks, trains[1].on.as_deref()),
            (None, Some("train 3"))
        );
        let waits: Vec<&str> = trains
            .iter()
            .flat_map(|t| &t.items)
            .map(|i| i.waits_on.as_str())
            .collect();
        assert_eq!(
            waits,
            [
                "Its train's CI",
                "PR 2040, ahead of it",
                "Its CI, then train 3",
                "Its turn on a train"
            ]
        );
        let ahead = &trains[1].items[0];
        assert_eq!(
            (ahead.stands.as_str(), ahead.place, ahead.tab.clone()),
            ("Testing next", Some(3), Some(Tab(9)))
        );
        assert_eq!(
            ahead.says,
            "Testing on train 4, on top of PRs 2040 and 219. Merges once its CI passes and train 3 has merged."
        );
        let steps: Vec<(&str, is::StepState, &str)> = ahead
            .steps
            .iter()
            .map(|s| (s.name.as_str(), s.state, s.line.as_str()))
            .collect();
        use is::StepState::{Done, Now, ToCome};
        assert_eq!(
            steps,
            [
                ("Review", Done, "2 clean rounds"),
                ("Checks", Done, "passed"),
                ("Queued", Done, "next"),
                ("Train", Now, "4, CI running"),
                ("Landed", ToCome, ""),
                ("Cleaned up", ToCome, ""),
            ]
        );
        assert_eq!(ahead.steps[2].at, Some(7));
        assert_eq!(ahead.title, "work");
        let waiting = &trains[2].items[0].steps[2];
        assert_eq!((waiting.line.as_str(), waiting.at), ("4th", None));
        assert_eq!(
            line(&all).as_deref(),
            Some("4 landing · 2 testing on train 3 · 1 testing next on train 4")
        );
        assert_eq!(line(&[]), None);
    }

    #[test]
    fn a_train_ahead_whose_ci_has_ended_waits_only_on_the_one_under_it() {
        let told = |passed: u32, failed: u32| {
            let ci = json!({ "since": 5, "checks": { "passed": passed, "failed": failed, "running": 0 } });
            let next = json!({ "train": "ci/train-4", "on": "ci/train-3", "next": true, "ci": ci, "under": [40] });
            let items = [
                header(Way::SwitchboardQueue, "acme/web"),
                in_queue(41, 2, next),
            ];
            let mut all = repositories(&items, 0);
            all[0].trains[0].items.remove(0)
        };
        let passed = told(6, 0);
        assert_eq!(passed.waits_on, "Train 3, to merge");
        assert_eq!(
            passed.says,
            "Its CI passed on train 4, on top of PR 40. Merges once train 3 has merged."
        );
        assert_eq!(passed.steps[3].line, "4, CI passed");
        let failed = told(5, 1);
        assert_eq!(failed.stands, "Check failed");
        assert_eq!(failed.steps[3].line, "4, a check failed");
    }

    #[test]
    fn a_full_tests_fix_says_its_train_runs_them() {
        let ci = json!({ "since": 5, "checks": null, "full": true });
        let fix = json!({ "train": "ci/train-3", "testing": true, "ci": ci, "under": [] });
        let items = [
            header(Way::SwitchboardQueue, "acme/web"),
            in_queue(40, 1, fix),
        ];
        let all = repositories(&items, 0);
        let told = &all[0].trains[0].items[0];
        assert_eq!(told.waits_on, "The full tests");
        assert!(told.says.starts_with("Running the full tests on train 3."));
        assert_eq!(told.steps[3].line, "3, full tests running");
    }

    #[test]
    fn a_step_says_what_it_can_t_do_and_none_is_made_up() {
        let stuck = Item::new("g1", "1. #41 a PR").data(json!({ "queue": {
            "number": 41, "position": 1, "state": "UNMERGEABLE", "eta": "" } }));
        let mut stuck = stuck;
        stuck.time = Some(7);
        let all = repositories(&[header(Way::GithubQueue, "acme/app"), stuck], 0);
        let steps = &all[0].trains[0].items[0].steps;
        assert!(steps.iter().all(|s| s.name != "Review"), "{steps:?}");
        let queued = steps.iter().find(|s| s.name == "Queued").unwrap();
        assert_eq!(
            (queued.state, queued.line.as_str(), queued.at),
            (is::StepState::Failed, "can't merge", None)
        );
    }

    #[test]
    fn githubs_queue_is_one_box_and_each_merged_pr_its_own() {
        let queued = |position: u64, state: &str, checks: Value| {
            Item::new(format!("g{position}"), "a PR").data(json!({ "queue": {
                "number": 200 + position, "position": position, "state": state, "author": "sam",
                "eta": "merges in ~2m", "checks": checks,
            } }))
        };
        let landed = |number: u64, cleaning: bool| {
            Item::new(format!("landed:{number}"), "one").data(json!({ "landed": {
                "way": "github-queue", "cleaning": cleaning, "number": number, "tab": "@4",
            } }))
        };
        let items = [
            header(Way::GithubQueue, "acme/app"),
            queued(
                1,
                "AWAITING_CHECKS",
                json!({ "passed": 4, "failed": 0, "running": 1 }),
            ),
            queued(3, "QUEUED", Value::Null),
            landed(318, false),
            landed(319, true),
        ];
        let all = repositories(&items, 0);
        let boxes: Vec<(&str, usize)> = all[0]
            .trains
            .iter()
            .map(|t| (t.name.as_str(), t.items.len()))
            .collect();
        assert_eq!(boxes, [("In the queue", 2), ("Merged", 1), ("Merged", 1)]);
        assert_eq!(
            all[0].trains[0].checks.map(|c| (c.passed, c.running)),
            Some((4, 1))
        );
        let queue = &all[0].trains[0].items;
        assert_eq!(
            (queue[0].waits_on.as_str(), queue[1].waits_on.as_str()),
            ("Its CI", "2 PRs ahead")
        );
        assert!(
            queue[0].says.ends_with(" Merges in ~2m."),
            "{}",
            queue[0].says
        );
        let merged = |at: usize| all[0].trains[at].items[0].waits_on.as_str();
        assert_eq!(
            (merged(1), merged(2)),
            ("Its worktree, still there", "Cleaning up")
        );
        assert_eq!(line(&all).as_deref(), Some("4 landing"));
    }
}

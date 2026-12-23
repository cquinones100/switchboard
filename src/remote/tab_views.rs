//! A tab's PR, ticket and note as a frontend of the core protocol is given
//! them (src/mux/frontends/outside.rs), from what the workspace already
//! holds: the lookups' facts of a PR and the copy the PR view (M-v) last
//! read, the Tickets view's tickets and the copy the ticket view (M-i) last
//! read, and the note M-e finds. Nothing here asks GitHub or Linear:
//! `tab_reads` reads the PR and ticket again into those copies.

use serde_json::Value;

use crate::facts::{Merge, PrFacts, PrState};
use crate::settings::{self, Key};
use crate::ui::kit::Mark;

/// Whether the phone shows a tab's views: within mission control's on
/// the phone, while both settings are on.
pub(crate) fn tab_views_on() -> bool {
    settings::is_on(Key::PHONE_VIEWS) && settings::is_on(Key::PHONE_TAB_VIEWS)
}

/// A PR's state in a word: merged, closed, a draft or open.
fn pr_state(state: PrState, draft: bool) -> &'static str {
    match state {
        PrState::Merged => "merged",
        PrState::Closed => "closed",
        PrState::Open if draft => "draft",
        PrState::Open => "open",
    }
}

/// GitHub's review decision in words, none while there is none.
fn review(decision: Option<&str>) -> Option<&'static str> {
    match decision? {
        "CHANGES_REQUESTED" => Some("changes asked"),
        "APPROVED" => Some("approved"),
        "REVIEW_REQUIRED" => Some("review needed"),
        _ => None,
    }
}

/// The PR's state as the view and the row read it: from the lookups'
/// facts, else from the copy the PR view last read.
pub struct PrRead {
    pub title: String,
    pub url: String,
    pub state: PrState,
    pub draft: bool,
    pub queued: bool,
    pub review: Option<String>,
    /// Passed, failing and running, counted.
    pub checks: Option<(u64, u64, u64)>,
}

pub fn read_pr(facts: Option<&PrFacts>, copy: Option<&Value>) -> PrRead {
    if let Some(f) = facts {
        return PrRead {
            title: f.title.clone(),
            url: f.url.clone(),
            state: f.state,
            draft: f.draft,
            queued: matches!(f.merge, Some(Merge::Queued { .. })),
            review: f.review_decision.clone(),
            checks: f
                .checks
                .map(|c| (c.pass.into(), c.fail.into(), c.pending.into())),
        };
    }
    let text = |k: &str| {
        copy.and_then(|c| c.get(k))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let listed = copy
        .map(crate::views::pr::checks_listed)
        .unwrap_or_default();
    let count = |m: Mark| listed.iter().filter(|(k, _)| *k == m).count() as u64;
    // GitHub's totals, counted as the lookups count theirs, since a copy
    // lists only the first hundred checks of a PR with more.
    let totals = copy
        .map(|c| crate::sources::prs::counted(crate::views::pr::rollup(c)))
        .map(|c| (c.pass.into(), c.fail.into(), c.pending.into()))
        .filter(|t| *t != (0, 0, 0));
    PrRead {
        title: text("title"),
        url: text("url"),
        state: match text("state").as_str() {
            "MERGED" => PrState::Merged,
            "CLOSED" => PrState::Closed,
            _ => PrState::Open,
        },
        draft: copy.and_then(|c| c.get("isDraft")).and_then(Value::as_bool) == Some(true),
        queued: copy
            .and_then(|c| c.get("mergeQueueEntry"))
            .is_some_and(Value::is_object),
        review: Some(text("reviewDecision")).filter(|r| !r.is_empty()),
        checks: totals.or_else(|| {
            (!listed.is_empty()).then(|| {
                (
                    count(Mark::Passed),
                    count(Mark::Failed),
                    count(Mark::Pending),
                )
            })
        }),
    }
}

/// A PR in a few words: what asks for you (changes asked, checks failing or
/// running), else its state, once it is `known`.
pub fn pr_line(pr: &PrRead, known: bool) -> String {
    let mut line = Vec::new();
    if let Some(words) = review(pr.review.as_deref()) {
        line.push(words.to_string());
    }
    let (_, fail, pending) = pr.checks.unwrap_or_default();
    if fail > 0 {
        line.push(format!("{fail} failing"));
    } else if pending > 0 {
        line.push(format!("{pending} running"));
    }
    if pr.queued {
        line.push("in the merge queue".into());
    }
    if line.is_empty() && known {
        line.push(pr_state(pr.state, pr.draft).to_string());
    }
    line.join(" · ")
}

/// Whether a PR view's copy is of this PR.
pub fn is_of(copy: &Value, number: u64) -> bool {
    copy.get("number").and_then(Value::as_u64) == Some(number)
}

/// A PR's checks by name, from the PR view's copy while it counts them as
/// what was read of it does: an older copy would name none of the ones
/// failing now.
pub fn checks_named(pr: &PrRead, copy: Option<&Value>) -> Vec<(Mark, String)> {
    let listed = copy
        .map(crate::views::pr::checks_listed)
        .unwrap_or_default();
    let count = |m: Mark| listed.iter().filter(|(k, _)| *k == m).count() as u64;
    let agrees = pr.checks.is_none_or(|checks| {
        (
            count(Mark::Passed),
            count(Mark::Failed),
            count(Mark::Pending),
        ) == checks
    });
    if agrees { listed } else { Vec::new() }
}

/// Of what the Tickets view holds of a ticket and the copy its view last
/// read, the one Linear updated last (`updatedAt`), the view's copy when
/// they agree or either doesn't say, so a read again on the phone shows.
pub fn newer(held: Option<Value>, read: Option<Value>) -> Option<Value> {
    let updated = |v: &Value| {
        v.get("updatedAt")
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    match (held, read) {
        (Some(held), Some(read)) => match (updated(&held), updated(&read)) {
            (Some(h), Some(r)) if h > r => Some(held),
            _ => Some(read),
        },
        (held, read) => read.or(held),
    }
}

/// A note's title: its file's name without `.md`, as Notes lists it.
pub fn note_title(note: &str) -> String {
    let name = note.rsplit('/').next().unwrap_or(note);
    name.strip_suffix(".md").unwrap_or(name).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Checks;
    use serde_json::json;

    fn facts() -> PrFacts {
        PrFacts {
            number: 41,
            title: "Time the redraw".into(),
            head: "redraw".into(),
            draft: false,
            repo: "acme/notes".into(),
            url: "https://github.com/acme/notes/pull/41".into(),
            state: PrState::Open,
            merge: None,
            checks: Some(Checks {
                pass: 2,
                fail: 1,
                pending: 0,
            }),
            review_decision: Some("CHANGES_REQUESTED".into()),
            additions: 1,
            deletions: 1,
        }
    }

    fn check(name: &str, conclusion: &str) -> Value {
        json!({ "__typename": "CheckRun", "name": name, "status": "COMPLETED", "conclusion": conclusion })
    }

    #[test]
    fn a_prs_line_says_what_asks_for_you() {
        let line = |f: Option<&PrFacts>| pr_line(&read_pr(f, None), f.is_some());
        assert_eq!(line(Some(&facts())), "changes asked · 1 failing");
        let merged = PrFacts {
            state: PrState::Merged,
            review_decision: None,
            checks: None,
            ..facts()
        };
        assert_eq!(line(Some(&merged)), "merged");
        assert_eq!(line(None), "");
    }

    #[test]
    fn a_prs_checks_are_named_only_by_a_copy_that_counts_them_alike() {
        let copy = json!({
            "number": 41,
            "last": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": { "nodes": [
                check("Formatting", "SUCCESS"), check("Clippy", "FAILURE"), check("Docs", "SUCCESS"),
            ] } } } }] },
        });
        assert!(is_of(&copy, 41) && !is_of(&copy, 42));
        let named = checks_named(&read_pr(Some(&facts()), None), Some(&copy));
        assert!(named.contains(&(Mark::Failed, "Clippy".into())));
        assert_eq!(named.len(), 3);
        let newer = PrFacts {
            checks: Some(Checks {
                pass: 1,
                fail: 2,
                pending: 0,
            }),
            ..facts()
        };
        assert!(checks_named(&read_pr(Some(&newer), None), Some(&copy)).is_empty());
    }

    #[test]
    fn a_pr_with_more_checks_than_its_copy_lists_counts_them_all() {
        let copy = json!({
            "number": 41, "title": "Time every redraw", "state": "OPEN",
            "last": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": {
                "checkRunCountsByState": [
                    { "state": "SUCCESS", "count": 149 }, { "state": "CANCELLED", "count": 1 },
                ],
                "statusContextCountsByState": [],
                "nodes": vec![check("Formatting", "SUCCESS"); 100],
            } } } }] },
        });
        let read = read_pr(None, Some(&copy));
        assert_eq!(read.checks, Some((149, 1, 0)));
        assert!(
            checks_named(&read, Some(&copy)).is_empty(),
            "not as if whole"
        );
    }

    #[test]
    fn a_tickets_view_takes_the_copy_linear_updated_last() {
        let at = |when: &str| json!({ "updatedAt": when });
        let (old, new) = (
            at("2026-12-01T09:00:00.000Z"),
            at("2026-12-14T09:00:00.000Z"),
        );
        assert_eq!(
            newer(Some(old.clone()), Some(new.clone())),
            Some(new.clone())
        );
        assert_eq!(
            newer(Some(new.clone()), Some(old.clone())),
            Some(new.clone())
        );
        assert_eq!(newer(Some(json!({})), Some(old.clone())), Some(old.clone()));
        assert_eq!(newer(Some(old.clone()), None), Some(old));
    }

    #[test]
    fn a_notes_title_is_its_files_name() {
        assert_eq!(note_title("plans/Plan - Redraw.md"), "Plan - Redraw");
    }
}

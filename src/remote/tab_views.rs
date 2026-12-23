//! A tab's own views on the phone (boards 189 and 190): its PR, its ticket
//! and its note, read only, as the PR view (M-v), the ticket view (M-i) and
//! M-e show them, from what the workspace already holds: the lookups'
//! facts of the tab's PR and the copy the PR view last read, the Tickets
//! view's Linear tickets and the copy the ticket view last read, and the
//! note's file. Nothing here asks GitHub or Linear: `tab_reads` reads the
//! PR and ticket again into those copies. The rows the panel's
//! list gives the tab's section, and what each view's route answers, are
//! built here as plain data; `phone::serve` puts them on the server. New
//! with the tab's views on the phone; no tmux-version file is behind it.

use serde_json::{Value, json};

use crate::facts::{Merge, PrFacts, PrState};
use crate::settings::{self, Key};
use crate::tickets::{Standing, Ticket};
use crate::ui::kit::{Mark, Tone};

use super::drawer::tone_name;

/// Whether the phone shows a tab's views: within mission control's on
/// the phone, while both settings are on.
pub(crate) fn tab_views_on() -> bool {
    settings::is_on(Key::PHONE_VIEWS) && settings::is_on(Key::PHONE_TAB_VIEWS)
}

/// What a tab can show on the phone, in the order its panel opens them,
/// the order a new tab opens them beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Kind {
    Pr,
    Ticket,
    Note,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Pr => "pr",
            Kind::Ticket => "ticket",
            Kind::Note => "note",
        }
    }

    pub fn of(name: &str) -> Option<Kind> {
        [Kind::Pr, Kind::Ticket, Kind::Note]
            .into_iter()
            .find(|k| k.name() == name)
    }
}

/// A fact shown as a chip, in its tone.
fn chip(text: &str, tone: Tone) -> Value {
    json!({ "text": text, "tone": tone_name(tone) })
}

/// A row of the panel's list in the tab's section: its kind, its name,
/// a line of what it holds and its mark.
fn row(kind: Kind, title: String, line: String, mark: Mark) -> Value {
    let (glyph, tone) = mark.look();
    json!({
        "kind": kind.name(),
        "title": title,
        "line": line,
        "mark": glyph,
        "tone": tone_name(tone),
    })
}

/// A PR's state as its chip says it: merged, closed, a draft or open.
fn pr_state(state: PrState, draft: bool) -> (&'static str, Tone) {
    match state {
        PrState::Merged => ("merged", Tone::Landing),
        PrState::Closed => ("closed", Tone::Failed),
        PrState::Open if draft => ("draft", Tone::Dim),
        PrState::Open => ("open", Tone::Done),
    }
}

/// GitHub's review decision in words, none while there is none.
fn review(decision: Option<&str>) -> Option<(&'static str, Tone)> {
    match decision? {
        "CHANGES_REQUESTED" => Some(("changes asked", Tone::Failed)),
        "APPROVED" => Some(("approved", Tone::Done)),
        "REVIEW_REQUIRED" => Some(("review needed", Tone::Needs)),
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

/// The checks summed up: how many failing or running of how many, in
/// their tone; none with no checks.
fn checks_said(checks: Option<(u64, u64, u64)>) -> Option<(String, Tone)> {
    let (pass, fail, pending) = checks?;
    let total = pass + fail + pending;
    if total == 0 {
        return None;
    }
    Some(if fail > 0 {
        (format!("{fail} of {total} failing"), Tone::Failed)
    } else if pending > 0 {
        (format!("{pending} of {total} running"), Tone::Working)
    } else {
        (format!("{total} passed"), Tone::Done)
    })
}

/// A PR in a few words: what asks for you (changes asked, checks failing or
/// running), else its state, once it is `known`.
pub fn pr_line(pr: &PrRead, known: bool) -> String {
    let mut line = Vec::new();
    if let Some((words, _)) = review(pr.review.as_deref()) {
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
        line.push(pr_state(pr.state, pr.draft).0.to_string());
    }
    line.join(" · ")
}

/// The tab's PR as a row of the panel's list: `PR #41` and its line.
pub fn pr_row(number: u64, facts: Option<&PrFacts>) -> Value {
    let pr = read_pr(facts, None);
    let (_, fail, pending) = pr.checks.unwrap_or_default();
    let changes = pr.review.as_deref() == Some("CHANGES_REQUESTED");
    let mark = match pr.state {
        PrState::Merged => Mark::Passed,
        PrState::Closed => Mark::Idle,
        PrState::Open if fail > 0 || changes => Mark::Failed,
        PrState::Open if pr.queued => Mark::Queued,
        PrState::Open if pending > 0 => Mark::Working,
        PrState::Open if pr.checks.is_some() => Mark::Passed,
        PrState::Open => Mark::Idle,
    };
    let line = pr_line(&pr, facts.is_some());
    row(Kind::Pr, format!("PR #{number}"), line, mark)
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

/// The tab's PR as its view on the phone shows it, board 189's first
/// phone: its number, title, state and review as chips, its checks, the
/// failing and running ones by name, and its description. `copy` is the
/// PR view's last copy, used only when it is of this PR, and in place of
/// the lookups' `facts` when it was read after them (`newer_copy`); `body`
/// the description the PR board last read, for when there is no copy.
pub fn pr_json(
    number: u64,
    facts: Option<&PrFacts>,
    copy: Option<&Value>,
    body: Option<&str>,
    newer_copy: bool,
) -> Value {
    let copy = copy.filter(|c| is_of(c, number));
    let facts = facts.filter(|_| copy.is_none() || !newer_copy);
    let pr = read_pr(facts, copy);
    // Its state only when something read it: a PR the lookups haven't
    // answered for, and the PR view hasn't read, may be merged or closed.
    let mut chips = Vec::new();
    if facts.is_some() || copy.is_some() {
        let (state, tone) = pr_state(pr.state, pr.draft);
        chips.push(chip(state, tone));
    }
    if pr.queued {
        chips.push(chip("in the merge queue", Tone::Landing));
    }
    if let Some((words, tone)) = review(pr.review.as_deref()) {
        chips.push(chip(words, tone));
    }
    // By name the failing and running ones, the passed ones on one line.
    let listed = checks_named(&pr, copy);
    let mut rows: Vec<Value> = listed
        .iter()
        .filter(|(m, _)| *m != Mark::Passed)
        .map(|(m, name)| {
            let (glyph, tone) = m.look();
            json!({ "mark": glyph, "tone": tone_name(tone), "name": name })
        })
        .collect();
    let passed: Vec<&str> = listed
        .iter()
        .filter(|(m, _)| *m == Mark::Passed)
        .map(|(_, n)| n.as_str())
        .collect();
    if let Some(first) = passed.first() {
        let name = match passed.len() {
            1 => first.to_string(),
            n => format!("{first} and {} more", n - 1),
        };
        let (glyph, tone) = Mark::Passed.look();
        rows.push(json!({ "mark": glyph, "tone": tone_name(tone), "name": name }));
    }
    let said = checks_said(pr.checks);
    let description = copy
        .and_then(|c| c.get("body"))
        .and_then(Value::as_str)
        .or(body);
    json!({
        "heading": format!("PR #{number}"),
        "number": number,
        "title": pr.title,
        "url": pr.url,
        "chips": chips,
        "checks": said.map(|(words, tone)| json!({
            "said": words,
            "tone": tone_name(tone),
            "rows": rows,
        })),
        "body": description,
    })
}

/// Where a ticket stands, as its mark.
fn mark_of((words, standing): (String, Standing)) -> (String, Mark) {
    let mark = match standing {
        Standing::Open => Mark::Comment,
        Standing::Working => Mark::Working,
        Standing::Done => Mark::Passed,
        Standing::Dropped => Mark::Failed,
    };
    (words, mark)
}

/// The tab's ticket as a row of the panel's list: `Ticket #163` or
/// `Ticket ENG-42`, its state when the Tickets view's lookup holds it.
pub fn ticket_row(short: &str, held: Option<&Value>) -> Value {
    let (line, mark) = held
        .and_then(crate::tickets::linear::state_of)
        .map(mark_of)
        .unwrap_or((String::new(), Mark::Comment));
    row(Kind::Ticket, format!("Ticket {short}"), line, mark)
}

/// The tab's ticket as its view on the phone shows it: its name, title,
/// state as a chip and its text, from `copy`, the ticket held or last
/// read for its view (a Linear ticket's fields, or a GitHub issue's);
/// only its name and link while there is none.
pub fn ticket_json(ticket: &Ticket, copy: Option<&Value>) -> Value {
    let text = |k: &str| {
        copy.and_then(|c| c.get(k))
            .and_then(Value::as_str)
            .map(str::to_string)
    };
    let read = ticket.read(copy);
    let (heading, state, body, url) = (read.heading, read.state.map(mark_of), read.body, read.url);
    json!({
        "heading": heading,
        "title": text("title").or_else(|| text("name")).unwrap_or_default(),
        "url": url,
        "chips": state.map(|(words, mark)| vec![chip(&words, mark.look().1)]).unwrap_or_default(),
        "body": body,
        "read": copy.is_some(),
    })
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

/// The tab's note as a row of the panel's list: `Note` and its title.
pub fn note_row(note: &str) -> Value {
    row(Kind::Note, "Note".into(), note_title(note), Mark::Note)
}

/// The tab's note as its view on the phone shows it: its title and its
/// Markdown without its ID line (`id::strip`), each checklist's boxes
/// drawn as Notes draws them.
pub fn note_json(note: &str, text: &str) -> Value {
    let text = crate::notes::id::strip(text);
    let text: Vec<String> = text
        .split('\n')
        .map(|line| {
            let indent = line.len() - line.trim_start().len();
            let (lead, rest) = line.split_at(indent);
            for (box_, drawn) in [("- [ ] ", "- ☐ "), ("- [x] ", "- ☑ "), ("- [X] ", "- ☑ ")]
            {
                if let Some(item) = rest.strip_prefix(box_) {
                    return format!("{lead}{drawn}{item}");
                }
            }
            line.to_string()
        })
        .collect();
    json!({
        "heading": note_title(note),
        "title": note_title(note),
        "body": text.join("\n"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facts::Checks;
    use crate::integrations::github::Repo;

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
    fn a_prs_row_says_what_asks_for_you() {
        let r = pr_row(41, Some(&facts()));
        assert_eq!(r["title"], "PR #41");
        assert_eq!(r["line"], "changes asked · 1 failing");
        assert_eq!(r["tone"], "failed");
        let mut merged = facts();
        merged.state = PrState::Merged;
        merged.review_decision = None;
        merged.checks = None;
        assert_eq!(pr_row(41, Some(&merged))["line"], "merged");
        assert_eq!(pr_row(41, None)["line"], "");
    }

    #[test]
    fn a_prs_view_takes_the_views_copy_only_when_it_is_of_that_pr() {
        let copy = json!({
            "number": 41,
            "body": "Time it on both fixtures.",
            "last": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": { "nodes": [
                check("Formatting", "SUCCESS"), check("Clippy", "FAILURE"), check("Docs", "SUCCESS"),
            ] } } } }] },
        });
        let v = pr_json(41, Some(&facts()), Some(&copy), Some("the board's"), false);
        assert_eq!(v["title"], "Time the redraw");
        assert_eq!(v["body"], "Time it on both fixtures.");
        assert_eq!(v["checks"]["said"], "1 of 3 failing");
        let rows: Vec<&str> = v["checks"]["rows"]
            .as_array()
            .unwrap()
            .iter()
            .map(|r| r["name"].as_str().unwrap())
            .collect();
        assert_eq!(rows, ["Clippy", "Formatting and 1 more"]);
        let chips: Vec<&str> = v["chips"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["text"].as_str().unwrap())
            .collect();
        assert_eq!(chips, ["open", "changes asked"]);
        // A copy counting otherwise than the lookups names none of them.
        let mut newer = facts();
        newer.checks = Some(Checks {
            pass: 1,
            fail: 2,
            pending: 0,
        });
        let v = pr_json(41, Some(&newer), Some(&copy), None, false);
        assert_eq!(
            (v["checks"]["said"].as_str(), v["checks"]["rows"].clone()),
            (Some("2 of 3 failing"), json!([]))
        );
        // Another PR's copy is left out, the board's description taken.
        let v = pr_json(42, Some(&facts()), Some(&copy), Some("the board's"), true);
        assert_eq!(v["title"], "Time the redraw");
        assert_eq!(v["body"], "the board's");
        assert_eq!(v["checks"]["rows"], json!([]));
    }

    #[test]
    fn a_pr_read_after_the_lookups_shows_as_it_was_read() {
        let copy = json!({
            "number": 41, "title": "Time every redraw", "state": "MERGED",
            "url": "https://github.com/acme/notes/pull/41", "reviewDecision": "APPROVED",
            "body": "Edited on GitHub.",
            "last": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": { "nodes": [
                check("Formatting", "SUCCESS"), check("Clippy", "SUCCESS"),
            ] } } } }] },
        });
        let v = pr_json(41, Some(&facts()), Some(&copy), None, true);
        assert_eq!(v["title"], "Time every redraw");
        assert_eq!(v["chips"][0]["text"], "merged");
        assert_eq!(v["chips"][1]["text"], "approved");
        assert_eq!(v["checks"]["said"], "2 passed");
        assert_eq!(v["checks"]["rows"][0]["name"], "Formatting and 1 more");
        // One read before them gives way to what they say.
        let v = pr_json(41, Some(&facts()), Some(&copy), None, false);
        assert_eq!(v["title"], "Time the redraw");
        assert_eq!(v["chips"][0]["text"], "open");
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
        let v = pr_json(41, Some(&facts()), Some(&copy), None, true);
        assert_eq!(v["checks"]["said"], "1 of 150 failing");
        assert_eq!(v["checks"]["rows"], json!([]), "not listed as if whole");
    }

    #[test]
    fn a_tickets_view_reads_an_issue_or_a_linear_ticket() {
        let issue = Ticket::Issue {
            repo: Repo {
                owner: "acme".into(),
                name: "notes".into(),
            },
            number: 163,
        };
        let v = ticket_json(
            &issue,
            Some(&json!({ "title": "Time it", "body": "Both.", "state": "open" })),
        );
        assert_eq!(v["heading"], "Issue #163");
        assert_eq!(v["body"], "Both.");
        assert_eq!(v["chips"][0]["text"], "open");
        assert_eq!(v["url"], "https://github.com/acme/notes/issues/163");
        let linear = Ticket::Linear("ENG-42".into());
        let held = json!({ "identifier": "ENG-42", "title": "Fix", "description": "Why.", "state": { "name": "In Progress", "type": "started" } });
        let v = ticket_json(&linear, Some(&held));
        assert_eq!(
            (v["heading"].as_str(), v["body"].as_str()),
            (Some("ENG-42"), Some("Why."))
        );
        assert_eq!(v["chips"][0]["tone"], "working");
        assert_eq!(ticket_row("ENG-42", Some(&held))["line"], "In Progress");
        assert_eq!(ticket_json(&linear, None)["body"], Value::Null);
        assert_eq!(ticket_json(&linear, None)["read"], false);
        assert_eq!(pr_json(41, None, None, None, false)["chips"], json!([]));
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
    fn a_notes_view_leaves_its_id_out_and_draws_its_boxes() {
        let v = note_json(
            "plans/Plan - Redraw.md",
            "# Plan\n- [x] Read\n  - [ ] Time\n<!-- note-id: n-0123456789ab -->\n",
        );
        assert_eq!(v["title"], "Plan - Redraw");
        assert_eq!(v["body"], "# Plan\n- ☑ Read\n  - ☐ Time\n");
        assert_eq!(note_row("Plan - Redraw.md")["line"], "Plan - Redraw");
    }
}

//! A PR and a ticket whole, as the core protocol gives them to a frontend
//! that draws its own views of them (src/mux/frontends/outside.rs): read
//! from the copies the PR view and the ticket view keep, whose queries ask
//! for all of it, by the same rules their boards are drawn by.

use serde_json::Value;
use switchboard_protocol::Millis;
use switchboard_protocol::state::{Check, CheckCounts, CheckState, PrState, TicketState, WholePr};
use switchboard_protocol::whole::{
    ChangedFile, CodePlace, Comment, CommentReply, Link, LinkedPr, Merge, MergeState, OtherTicket,
    Person, PrAbout, RelatedTicket, Relation, Reviewer, TicketAbout,
};

use super::pr::{self, THREADS, count, nodes, str_at};
use super::ready;
use super::ticket::{PR_LINK, tidy};
use crate::mission::view_text::Text;
use crate::tickets::{self, Standing, Ticket};
use crate::ui::kit::Mark;
use crate::util;

fn small(n: u64) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

fn some(v: &Value, path: &str) -> Option<String> {
    Some(str_at(v, path))
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

fn at(v: &Value, path: &str) -> Option<Millis> {
    let when = str_at(v, path).parse::<jiff::Timestamp>().ok()?;
    Some(when.as_millisecond())
}

/// A PR's checks by name, those that need you first.
pub fn checks(copy: &Value) -> Vec<Check> {
    let marked = pr::checks_marked(copy).into_iter();
    marked
        .map(|c| Check {
            name: c.name.to_string(),
            state: match c.mark {
                Mark::Failed => CheckState::Failed,
                Mark::Pending => CheckState::Running,
                _ => CheckState::Passed,
            },
            required: c.required,
            took: c.took,
        })
        .collect()
}

/// A GitHub account, as GraphQL names one under `path`.
fn author(v: &Value, path: &str) -> Person {
    let by = v.pointer(path).unwrap_or(&Value::Null);
    let name = some(by, "/login");
    Person {
        is_bot: str_at(by, "/__typename") == "Bot"
            || name.as_ref().is_some_and(|n| n.ends_with("[bot]")),
        name,
    }
}

fn merge_of(copy: &Value) -> Option<Merge> {
    let verdict = ready::verdict(copy, pr::rollup(copy))?;
    Some(Merge {
        state: match verdict.mark {
            Mark::Passed => MergeState::Ready,
            Mark::Needs => MergeState::Behind,
            Mark::Failed => MergeState::Blocked,
            Mark::Landing => MergeState::Queued,
            _ => MergeState::Waiting,
        },
        line: verdict.chip,
        said: verdict.said,
        reasons: verdict.reasons,
        checks_fail: verdict.failing,
        conflicts: verdict.conflicts,
    })
}

/// What the PR view's copy says of a PR beside its lists' facts.
pub fn pr_about(copy: &Value) -> PrAbout {
    let by = author(copy, "/author");
    let url = str_at(copy, "/url");
    let is_by_author = |who: &Person| who.name.is_some() && who.name == by.name;
    let comments = nodes(copy, "/comments/nodes").iter().enumerate();
    let comments = comments.map(|(i, c)| {
        let who = author(c, "/author");
        let its = some(c, "/url");
        Comment {
            id: its.clone().unwrap_or_else(|| format!("{url}#comment-{i}")),
            by_author: is_by_author(&who),
            by: who,
            at: at(c, "/createdAt"),
            text: str_at(c, "/body").into(),
            url: its,
            place: None,
            replies: Vec::new(),
            replies_in_all: 0,
        }
    });
    let is_open = |t: &&Value| t.get("isResolved").and_then(Value::as_bool) != Some(true);
    let threads = nodes(copy, "/reviewThreads/nodes").iter().filter(is_open);
    let open = threads.clone().count();
    let threads = threads.take(THREADS).enumerate().map(|(i, t)| {
        let first = nodes(t, "/comments/nodes").first().unwrap_or(&Value::Null);
        let who = author(first, "/author");
        let its = some(first, "/url");
        let replies = count(t, "/comments/totalCount").saturating_sub(1);
        let last = nodes(t, "/latest/nodes").last().filter(|_| replies > 0);
        let code = str_at(first, "/diffHunk").lines().last();
        Comment {
            id: its.clone().unwrap_or_else(|| format!("{url}#thread-{i}")),
            by_author: is_by_author(&who),
            by: who,
            at: at(first, "/createdAt"),
            text: str_at(first, "/body").into(),
            url: its,
            place: Some(CodePlace {
                path: str_at(t, "/path").into(),
                line: t.get("line").and_then(Value::as_u64).map(small),
                code: code.filter(|l| !l.trim().is_empty()).map(str::to_string),
            }),
            replies: last
                .map(|r| CommentReply {
                    id: None,
                    by: author(r, "/author"),
                    at: at(r, "/createdAt"),
                    text: str_at(r, "/body").into(),
                })
                .into_iter()
                .collect(),
            replies_in_all: small(replies),
        }
    });
    let files = nodes(copy, "/files/nodes");
    PrAbout {
        opened: at(copy, "/createdAt"),
        base: str_at(copy, "/baseRefName").into(),
        head: str_at(copy, "/headRefName").into(),
        commits: small(count(copy, "/commits/totalCount")),
        added: small(count(copy, "/additions")),
        removed: small(count(copy, "/deletions")),
        merge: merge_of(copy),
        comments: comments.collect(),
        threads: threads.collect(),
        checks: {
            let (total, passed, failed) = pr::checks_counted(copy);
            CheckCounts {
                passed: small(passed),
                failed: small(failed),
                running: small(total - passed - failed),
            }
        },
        threads_left: small(open.saturating_sub(THREADS) as u64),
        reviewers: pr::reviewers(copy)
            .into_iter()
            .map(|r| Reviewer {
                name: r.name.to_string(),
                said: r.said,
            })
            .collect(),
        files: files
            .iter()
            .map(|f| ChangedFile {
                path: str_at(f, "/path").into(),
                added: small(count(f, "/additions")),
                removed: small(count(f, "/deletions")),
            })
            .collect(),
        files_in_all: small(count(copy, "/changedFiles").max(files.len() as u64)),
        by,
    }
}

/// What a ticket's text is as a frontend shows it: Linear's bare links to
/// its tickets named by them.
pub fn ticket_text(ticket: &Ticket, text: String) -> String {
    match ticket {
        Ticket::Issue { .. } => text,
        _ => tidy(&text),
    }
}

/// What the ticket view's copy says of a ticket beside its lists' facts;
/// none of a project, which has a view of its own.
pub fn ticket_about(ticket: &Ticket, copy: &Value) -> Option<TicketAbout> {
    match ticket {
        Ticket::Issue { .. } => Some(issue_about(copy)),
        Ticket::Linear(_) => Some(linear_about(copy)),
        Ticket::Project(_) => None,
    }
}

/// What is written in a PR, for the commands that list what is in front.
pub fn pr_texts(pr: &WholePr) -> Vec<Text> {
    let about = pr.about.iter();
    let said = about.flat_map(|a| a.comments.iter().chain(&a.threads));
    texts(pr.text.as_deref(), said).collect()
}

/// `pr_texts` of a ticket, with what it is tied to and links to.
pub fn ticket_texts(text: Option<&str>, about: &TicketAbout) -> Vec<Text> {
    let about = std::iter::once(about);
    let said = about.clone().flat_map(|a| &a.comments);
    let others = about.clone().flat_map(|a| {
        let related = a.related.iter().map(|r| &r.ticket);
        a.parent.iter().chain(&a.sub_issues).chain(related)
    });
    let others = others.filter_map(|t| {
        Some(Text {
            from: format!("{} {}", t.name, t.title),
            text: t.url.clone()?,
        })
    });
    let links = about.flat_map(|a| {
        let prs = a.prs.iter().map(|p| (&p.title, &p.url));
        prs.chain(a.links.iter().map(|l| (&l.title, &l.url)))
    });
    let links = links.map(|(title, url)| Text {
        from: title.clone(),
        text: url.clone(),
    });
    texts(text, said).chain(others).chain(links).collect()
}

fn texts<'a>(
    description: Option<&'a str>,
    said: impl Iterator<Item = &'a Comment>,
) -> impl Iterator<Item = Text> {
    let by = |who: &Person, text: &str| Text {
        from: who.name.clone().unwrap_or_else(|| "a comment".into()),
        text: text.into(),
    };
    let said = said.flat_map(move |c| {
        let replies = c.replies.iter().map(move |r| by(&r.by, &r.text));
        std::iter::once(by(&c.by, &c.text)).chain(replies)
    });
    let description = description.map(|text| Text {
        from: "the description".into(),
        text: text.into(),
    });
    description.into_iter().chain(said)
}

fn names(v: &Value, path: &str, field: &str) -> Vec<String> {
    nodes(v, path)
        .iter()
        .filter_map(|x| some(x, field))
        .collect()
}

fn issue_about(copy: &Value) -> TicketAbout {
    let who = |v: &Value| Person {
        name: some(v, "/user/login"),
        is_bot: str_at(v, "/user/type") == "Bot",
    };
    let by = who(copy);
    let mut said: Vec<&Value> = nodes(copy, "/comments_read").iter().collect();
    said.sort_by_key(|c| str_at(c, "/created_at"));
    let comments = said.into_iter().enumerate().map(|(i, c)| {
        let author = who(c);
        let url = some(c, "/html_url");
        Comment {
            id: url.clone().unwrap_or_else(|| format!("comment-{i}")),
            by_author: author.name.is_some() && author.name == by.name,
            by: author,
            at: at(c, "/created_at"),
            text: str_at(c, "/body").into(),
            url,
            place: None,
            replies: Vec::new(),
            replies_in_all: 0,
        }
    });
    TicketAbout {
        opened: at(copy, "/created_at"),
        assignees: names(copy, "/assignees", "/login"),
        priority: None,
        estimate: None,
        labels: names(copy, "/labels", "/name"),
        project: None,
        cycle: None,
        milestone: some(copy, "/milestone/title"),
        parent: None,
        sub_issues: Vec::new(),
        related: Vec::new(),
        prs: Vec::new(),
        links: Vec::new(),
        comments: comments.collect(),
        by,
    }
}

/// Another of Linear's tickets, as one names it.
fn other(issue: &Value) -> OtherTicket {
    let (line, standing) = tickets::linear::state_of(issue).unzip();
    OtherTicket {
        name: str_at(issue, "/identifier").into(),
        title: str_at(issue, "/title").into(),
        url: some(issue, "/url"),
        line: line.unwrap_or_default(),
        state: standing.map(state_of),
    }
}

pub fn state_of(standing: Standing) -> TicketState {
    match standing {
        Standing::Open => TicketState::Open,
        Standing::Working => TicketState::Working,
        Standing::Done => TicketState::Done,
        Standing::Dropped => TicketState::Dropped,
    }
}

fn linear_about(copy: &Value) -> TicketAbout {
    let who = |v: &Value| {
        let user = some(v, "/user/name");
        Person {
            is_bot: user.is_none() && some(v, "/botActor/name").is_some(),
            name: user.or_else(|| some(v, "/botActor/name")),
        }
    };
    let mut said: Vec<&Value> = nodes(copy, "/comments/nodes").iter().collect();
    said.sort_by_key(|c| str_at(c, "/createdAt"));
    let threads = said.iter().filter(|c| some(c, "/parent/id").is_none());
    let comments = threads.enumerate().map(|(i, c)| {
        let id = some(c, "/id");
        let is_answer = |r: &&&Value| id.is_some() && some(r, "/parent/id") == id;
        let replies: Vec<CommentReply> = said
            .iter()
            .filter(is_answer)
            .map(|r| CommentReply {
                id: some(r, "/id"),
                by: who(r),
                at: at(r, "/createdAt"),
                text: tidy(str_at(r, "/body")),
            })
            .collect();
        let writer = some(c, "/user/id");
        Comment {
            by: who(c),
            by_author: writer.is_some() && writer == some(copy, "/creator/id"),
            at: at(c, "/createdAt"),
            text: tidy(str_at(c, "/body")),
            url: some(c, "/url"),
            place: None,
            replies_in_all: small(replies.len() as u64),
            replies,
            id: id.unwrap_or_else(|| format!("comment-{i}")),
        }
    });
    let said_of = |path: &str| copy.pointer(path).filter(|v| !v.is_null());
    let cycle = said_of("/cycle").and_then(|c| {
        let number = c.get("number").filter(|n| !n.is_null());
        some(c, "/name").or_else(|| number.map(|n| format!("Cycle {}", util::js_string(n))))
    });
    let (mut prs, mut links) = (Vec::new(), Vec::new());
    for a in nodes(copy, "/attachments/nodes") {
        let url = str_at(a, "/url").to_string();
        let title = str_at(a, "/title").to_string();
        let number = PR_LINK.captures(&url).and_then(|c| c[1].parse().ok());
        match number {
            Some(number) => prs.push(LinkedPr {
                number,
                title,
                state: match str_at(a, "/metadata/status") {
                    "merged" => Some(PrState::Merged),
                    "closed" => Some(PrState::Closed),
                    "draft" => Some(PrState::Draft),
                    "open" | "inReview" | "approved" => Some(PrState::Open),
                    _ => None,
                },
                url,
            }),
            None => links.push(Link {
                title: Some(title)
                    .filter(|t| !t.is_empty())
                    .unwrap_or_else(|| url.clone()),
                url,
            }),
        }
    }
    let related = nodes(copy, "/relations/nodes")
        .iter()
        .map(|r| RelatedTicket {
            how: match str_at(r, "/type") {
                "blocks" => Relation::Blocks,
                "duplicate" => Relation::Duplicates,
                _ => Relation::Related,
            },
            ticket: other(r.get("relatedIssue").unwrap_or(&Value::Null)),
        });
    TicketAbout {
        by: Person {
            name: some(copy, "/creator/name"),
            is_bot: false,
        },
        opened: at(copy, "/createdAt"),
        assignees: some(copy, "/assignee/name").into_iter().collect(),
        priority: some(copy, "/priorityLabel").filter(|p| p != "No priority"),
        estimate: said_of("/estimate").map(util::js_string),
        labels: names(copy, "/labels/nodes", "/name"),
        project: some(copy, "/project/name"),
        cycle,
        milestone: None,
        parent: said_of("/parent").map(other),
        sub_issues: nodes(copy, "/children/nodes").iter().map(other).collect(),
        related: related.collect(),
        prs,
        links,
        comments: comments.collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use switchboard_protocol::whole::Reviewed;

    #[test]
    fn a_check_says_how_long_it_ran_once_it_has_ended() {
        let run = |name: &str, status: &str, ended: Value| {
            serde_json::json!({ "__typename": "CheckRun", "name": name, "status": status,
                "conclusion": "SUCCESS", "startedAt": "2026-10-01T10:00:00Z", "completedAt": ended })
        };
        let nodes = [
            run("done", "COMPLETED", "2026-10-01T10:03:10Z".into()),
            run("going", "IN_PROGRESS", Value::Null),
        ];
        let copy = serde_json::json!({ "last": { "nodes": [{ "commit": {
            "statusCheckRollup": { "contexts": { "nodes": nodes } } } }] } });
        let mut took: Vec<_> = checks(&copy)
            .into_iter()
            .map(|c| (c.name, c.took))
            .collect();
        took.sort();
        assert_eq!(
            took,
            [("done".into(), Some(190_000)), ("going".into(), None)]
        );
    }

    #[test]
    fn a_pr_whole_has_what_its_board_shows() {
        let copy = pr::tests::rich();
        let about = pr_about(&copy);
        assert_eq!(about.by.name.as_deref(), Some("priya"));
        assert_eq!(
            (about.base.as_str(), about.head.as_str()),
            ("main", "priya/notes-bench")
        );
        assert_eq!((about.commits, about.added, about.removed), (4, 812, 14));
        assert_eq!((about.files.len(), about.files_in_all), (10, 10));
        // The one thread still open, with its last reply.
        let [thread] = about.threads.as_slice() else {
            panic!("{:?}", about.threads);
        };
        assert_eq!(thread.place.as_ref().and_then(|p| p.line), Some(38));
        assert_eq!(thread.replies_in_all, 2);
        assert_eq!(thread.replies[0].by.name.as_deref(), Some("priya"));
        let [comment] = about.comments.as_slice() else {
            panic!("{:?}", about.comments);
        };
        assert_eq!(
            comment.at,
            Some(
                "2026-11-08T10:00:00Z"
                    .parse::<jiff::Timestamp>()
                    .unwrap()
                    .as_millisecond()
            )
        );
        assert!(!comment.by_author);
        let said: Vec<(&str, Reviewed)> = about
            .reviewers
            .iter()
            .map(|r| (r.name.as_str(), r.said))
            .collect();
        assert_eq!(
            said,
            [
                ("ana", Reviewed::RequestedAgain),
                ("lee", Reviewed::Approved),
                ("jo", Reviewed::Requested),
                ("core", Reviewed::Requested)
            ]
        );
    }

    #[test]
    fn a_bot_is_one_wherever_it_writes() {
        let mut copy = pr::tests::rich();
        let bot = serde_json::json!({ "login": "ci-notes", "__typename": "Bot" });
        copy["author"] = bot.clone();
        let threads = copy["reviewThreads"]["nodes"].as_array_mut().unwrap();
        for thread in threads {
            for said in ["/comments/nodes/0", "/latest/nodes/0"] {
                if let Some(said) = thread.pointer_mut(said) {
                    said["author"] = bot.clone();
                }
            }
        }
        let about = pr_about(&copy);
        let thread = &about.threads[0];
        assert!(about.by.is_bot && thread.by.is_bot && thread.replies[0].by.is_bot);
        // Which GitHub says only where it is asked.
        for query in [pr::QUERY, pr::THREADS_QUERY] {
            let words = query.split("author { login } ").skip(1);
            assert!(words.clone().all(|w| w.starts_with("state")), "{query}");
        }
    }

    #[test]
    fn a_prs_checks_say_which_are_required_and_whether_it_can_merge() {
        let mut copy = pr::tests::rich();
        copy["mergeStateStatus"] = "DIRTY".into();
        copy["mergeable"] = "CONFLICTING".into();
        copy["last"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["nodes"][0]["isRequired"] =
            true.into();
        copy["last"]["nodes"][0]["commit"]["statusCheckRollup"]["contexts"]["checkRunCountsByState"] = serde_json::json!([
            { "state": "SUCCESS", "count": 129 }, { "state": "FAILURE", "count": 2 }
        ]);
        let about = pr_about(&copy);
        // The counts are every check's, past the hundred that come by name.
        assert_eq!((about.checks.passed, about.checks.failed), (129, 2));
        let merge = about.merge.unwrap();
        assert_eq!(merge.state, MergeState::Blocked);
        assert_eq!(merge.line, "Conflicts with main");
        assert!(merge.conflicts && merge.checks_fail);
        let named: Vec<(String, CheckState, Option<bool>)> = checks(&copy)
            .into_iter()
            .map(|c| (c.name, c.state, c.required))
            .collect();
        assert_eq!(
            named,
            [
                ("deploy".into(), CheckState::Failed, None),
                ("test (macos)".into(), CheckState::Running, None),
                ("fmt".into(), CheckState::Passed, Some(true))
            ]
        );
    }

    #[test]
    fn a_linear_ticket_whole_has_its_threads_and_what_it_is_tied_to() {
        let ticket = Ticket::Linear("AB-1".into());
        let mut copy = super::super::ticket::tests::issue();
        for at in [
            "/parent",
            "/children/nodes/0",
            "/relations/nodes/0/relatedIssue",
        ] {
            let other = copy.pointer_mut(at).unwrap();
            let name = other["identifier"].as_str().unwrap();
            other["url"] = format!("https://linear.app/x/issue/{name}").into();
        }
        let about = ticket_about(&ticket, &copy).unwrap();
        // What it is tied to is among its links.
        let said = ticket_texts(Some("Slow"), &about);
        for other in [
            about.parent.as_ref().unwrap(),
            &about.sub_issues[0],
            &about.related[0].ticket,
        ] {
            let named = said.iter().find(|t| t.from.starts_with(&other.name));
            assert_eq!(named.map(|t| &t.text), other.url.as_ref(), "{said:?}");
        }
        assert_eq!(about.assignees, ["Jo"]);
        assert_eq!(about.priority.as_deref(), Some("High"));
        assert_eq!(about.estimate.as_deref(), Some("3"));
        assert_eq!(about.cycle.as_deref(), Some("Cycle 7"));
        assert_eq!(about.parent.map(|p| p.name).as_deref(), Some("AB-0"));
        assert_eq!(about.sub_issues[0].line, "Todo");
        assert_eq!(about.related[0].how, Relation::Blocks);
        assert_eq!(about.related[0].ticket.state, None);
        assert_eq!((about.prs[0].number, about.links.len()), (12, 0));
        let threads: Vec<(&str, bool, usize)> = about
            .comments
            .iter()
            .map(|c| (c.text.as_str(), c.by.is_bot, c.replies.len()))
            .collect();
        assert_eq!(
            threads,
            [("Where is it slow?", true, 1), ("Found it.", false, 0)]
        );
    }

    #[test]
    fn a_github_issue_whole_has_its_comments_and_milestone() {
        let about = issue_about(&super::super::issue::tests::issue());
        assert_eq!(about.milestone.as_deref(), Some("v1"));
        assert_eq!(about.labels, ["autopilot"]);
        let said: Vec<(&str, bool)> = about
            .comments
            .iter()
            .map(|c| (c.text.as_str(), c.by_author))
            .collect();
        assert_eq!(said, [("Which widget?", false), ("Found it.", true)]);
    }
}

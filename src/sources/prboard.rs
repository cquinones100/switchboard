//! Mission control's PR board, ported from lib/sidebar/prboard.js: your pull
//! requests in the repositories your tabs are in, as columns by where they
//! stand (Draft, In review, Approved, Landing, and Merged in the last
//! `MERGED_DAYS`), from two GitHub searches. Only those repositories, so old
//! pull requests elsewhere stay off the board: each tab's origin, and in a
//! fork's clone the project its `upstream` remote names, where the PRs from
//! your fork are (`super::pr_repos_of`).
//!
//! The merged column changes far less than the rest, so it is searched for
//! only every `MERGED_EVERY`, or when the repositories change; in between,
//! the last answer is kept and only the open PRs are asked for.
//!
//! The view's items come column by column, each with its column as `group`;
//! `COLUMNS` names them in order, so an empty column is still drawn.

use std::time::Duration;

use serde_json::{Value, json};

use super::{in_columns, ms_of, text};
use crate::integrations::github;
use crate::items::{Item, State, Target};

/// The board's columns: a PR with changes asked for in a column of its own.
pub const COLUMNS: &[&str] = &[
    "Draft",
    "In review",
    "Changes asked",
    "Approved",
    LANDING,
    "Merged",
];

/// The column of PRs on their way in, by their repository's way (board
/// 195): GitHub's merge queue as GitHub says, Switchboard's as the server
/// joins it (`Server::landing_prs`).
pub const LANDING: &str = "Landing";

pub const MERGED_DAYS: i64 = 7;
pub const MERGED_EVERY: Duration = Duration::from_secs(10 * 60);

const FIELDS: &str = "... on PullRequest { number title url headRefName isCrossRepository headRepositoryOwner { login } isDraft state reviewDecision mergedAt mergedBy { login } body additions deletions author { login } repository { nameWithOwner } mergeQueueEntry { position } commitCount: commits { totalCount } commits(last: 1) { nodes { commit { statusCheckRollup { state } } } } reviewRequests(first: 10) { nodes { requestedReviewer { ... on User { login } ... on Team { name } } } } latestReviews(first: 10) { nodes { author { login } } } latestOpinionatedReviews(first: 10) { nodes { state author { login } } } }";

fn column_of(pr: &Value) -> &'static str {
    if text(pr, "/state") == "MERGED" {
        "Merged"
    } else if pr.get("mergeQueueEntry").is_some_and(|e| !e.is_null()) {
        LANDING
    } else if pr.get("isDraft").and_then(Value::as_bool) == Some(true) {
        "Draft"
    } else if text(pr, "/reviewDecision") == "CHANGES_REQUESTED" {
        "Changes asked"
    } else if text(pr, "/reviewDecision") == "APPROVED" {
        "Approved"
    } else {
        "In review"
    }
}

/// A board card: the PR and its title, then its repository, its checks, its
/// review and its place in the queue. Failing checks or changes asked for
/// need you. A PR with changes asked for has a column of its own, and the
/// card carries its reviewers and what its description beside the board
/// shows.
pub fn item_of(pr: &Value) -> Option<Item> {
    let number = pr.get("number").and_then(Value::as_u64)?;
    let url = text(pr, "/url");
    let repo = text(pr, "/repository/nameWithOwner");
    let checks = text(pr, "/commits/nodes/0/commit/statusCheckRollup/state");
    let failing = checks == "FAILURE" || checks == "ERROR";
    let changes = text(pr, "/reviewDecision") == "CHANGES_REQUESTED";
    let position = pr
        .pointer("/mergeQueueEntry/position")
        .and_then(Value::as_u64);
    let marks: Vec<String> = [
        repo.split('/').nth(1).unwrap_or("").to_string(),
        match checks {
            _ if failing => "✗ checks".into(),
            "PENDING" => format!("{} checks", crate::sidebar::text::pending_mark()),
            "SUCCESS" => "✓ checks".into(),
            _ => String::new(),
        },
        if changes {
            "changes requested".into()
        } else {
            String::new()
        },
        position.map(|p| format!("queue {p}")).unwrap_or_default(),
    ]
    .into_iter()
    .filter(|m| !m.is_empty())
    .collect();
    // UX 2.0's cards show the checks as a mark of their own, and the rest
    // on their last line without them.
    let check = match checks {
        _ if failing => "failure",
        "PENDING" => "pending",
        "SUCCESS" => "success",
        _ => "",
    };
    let meta = marks
        .iter()
        .filter(|m| !m.ends_with("checks"))
        .map(String::as_str)
        .collect::<Vec<_>>()
        .join(" · ");
    let logins = |path: &str, field: &str| -> Vec<String> {
        pr.pointer(path)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|n| n.pointer(field).and_then(Value::as_str))
            .map(str::to_string)
            .collect()
    };
    let mut reviewers = logins("/reviewRequests/nodes", "/requestedReviewer/login");
    reviewers.extend(logins("/reviewRequests/nodes", "/requestedReviewer/name"));
    let asked = reviewers.clone();
    // The latest review of each may be a comment left after they approved.
    let reviews = pr
        .pointer("/latestOpinionatedReviews/nodes")
        .and_then(Value::as_array);
    let approved_by: Vec<&str> = reviews
        .into_iter()
        .flatten()
        .filter(|r| text(r, "/state") == "APPROVED")
        .map(|r| text(r, "/author/login"))
        .filter(|login| !login.is_empty())
        .collect();
    for login in logins("/latestReviews/nodes", "/author/login") {
        if !reviewers.contains(&login) {
            reviewers.push(login);
        }
    }
    let state = if failing || changes {
        State::Attention
    } else if text(pr, "/state") == "MERGED" {
        State::Idle
    } else {
        State::Active
    };
    let mut item = Item::new(url, format!("#{number} {}", text(pr, "/title")))
        .detail(marks.join(" · "))
        .state(state)
        .target(Target::Url(url.to_string()))
        .group(column_of(pr))
        .data(json!({
            "pr": {
                "number": number, "repo": repo, "branch": text(pr, "/headRefName"),
                "cross": pr.get("isCrossRepository").and_then(Value::as_bool) == Some(true),
                "headOwner": text(pr, "/headRepositoryOwner/login"),
            },
            "url": url,
            "checks": check,
            "review": text(pr, "/reviewDecision"),
            "meta": meta,
            "reviewers": reviewers.join(", "),
            "asked": asked,
            "approvedBy": approved_by,
            "author": text(pr, "/author/login"),
            "mergedBy": text(pr, "/mergedBy/login"),
            "commits": pr.pointer("/commitCount/totalCount").and_then(Value::as_u64),
            "additions": pr.get("additions").and_then(Value::as_u64),
            "deletions": pr.get("deletions").and_then(Value::as_u64),
            "body": text(pr, "/body"),
            // Its place in GitHub's merge queue, as its card says it.
            "landing": position.map(|p| format!("GitHub's · {}", crate::sidebar::text::ordinal(p as u32))),
            // The same, shorter, for a card that says its tab beside it.
            "place": position.map(|p| format!("GitHub's, {}", crate::sidebar::text::ordinal(p as u32))),
            "way": position.map(|_| crate::repos::Way::GithubQueue.key()),
        }));
    item.time = ms_of(pr.get("mergedAt").and_then(Value::as_str));
    Some(item)
}

/// Lays out search results as the board: each PR once, column by column,
/// the merged ones newest first.
pub fn board_from(prs: &[Value]) -> Vec<Item> {
    let mut seen = std::collections::HashSet::new();
    let mut items: Vec<Item> = prs
        .iter()
        .filter_map(item_of)
        .filter(|i| seen.insert(i.id.clone()))
        .collect();
    // A stable sort, so only the merged column changes order.
    items.sort_by_key(|i| {
        if i.group.as_deref() == Some("Merged") {
            -i.time.unwrap_or(0)
        } else {
            0
        }
    });
    in_columns(COLUMNS, items)
}

/// The merged PRs as last searched for: the repositories asked about, when,
/// and what came back.
#[derive(Clone, Debug, Default)]
pub struct Board {
    merged: Option<(String, i64, Vec<Value>)>,
}

impl Board {
    /// Whether the next look asks for merged PRs too: the first time, when
    /// the repositories (`scope`) changed, or `MERGED_EVERY` after the last.
    pub fn wants_merged(&self, scope: &str, now_ms: i64) -> bool {
        match &self.merged {
            None => true,
            Some((was, at, _)) => was != scope || now_ms - at >= MERGED_EVERY.as_millis() as i64,
        }
    }

    /// Takes an answer, keeping the merged PRs when it had none, and gives
    /// the board's items.
    pub fn take(
        &mut self,
        scope: &str,
        now_ms: i64,
        open: Vec<Value>,
        merged: Option<Vec<Value>>,
    ) -> Vec<Item> {
        if let Some(merged) = merged {
            self.merged = Some((scope.to_string(), now_ms, merged));
        }
        let mut all = open;
        if let Some((_, _, merged)) = &self.merged {
            all.extend(merged.iter().cloned());
        }
        board_from(&all)
    }
}

/// The search scope for the repositories, `repo:a/b repo:c/d`.
pub fn scope_of(repos: &[String]) -> String {
    repos
        .iter()
        .map(|r| format!("repo:{r}"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Searches for your open PRs, and the merged ones too when `with_merged`.
pub async fn fetch(
    scope: String,
    with_merged: bool,
    now_ms: i64,
) -> anyhow::Result<(Vec<Value>, Option<Vec<Value>>)> {
    let since = jiff::Timestamp::from_millisecond(now_ms - MERGED_DAYS * 86_400_000)
        .map(|t| t.to_string()[..10].to_string())
        .unwrap_or_default();
    let (query, variables) = if with_merged {
        (
            format!(
                "query($open: String!, $merged: String!) {{ open: search(query: $open, type: ISSUE, first: 50) {{ nodes {{ {FIELDS} }} }} merged: search(query: $merged, type: ISSUE, first: 30) {{ nodes {{ {FIELDS} }} }} }}"
            ),
            json!({
                "open": format!("is:pr is:open author:@me {scope}"),
                "merged": format!("is:pr is:merged author:@me merged:>={since} {scope}"),
            }),
        )
    } else {
        (
            format!(
                "query($open: String!) {{ open: search(query: $open, type: ISSUE, first: 50) {{ nodes {{ {FIELDS} }} }} }}"
            ),
            json!({ "open": format!("is:pr is:open author:@me {scope}") }),
        )
    };
    let data = github::graphql(&query, variables, "sidebar: PR board").await?;
    let nodes = |name: &str| {
        data.pointer(&format!("/{name}/nodes"))
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default()
    };
    Ok((nodes("open"), with_merged.then(|| nodes("merged"))))
}

/// The open PR on the board from `branch` of the clone whose origin is
/// `origin`, with the repository it is in: one in origin from origin itself,
/// else one in `upstream` (a fork's clone's) from origin's owner's fork, as
/// `github::branch_pr` takes them, so a PR from a fork's branch of the
/// same name never counts; of several, the newest (the highest number),
/// as that lookup takes it.
pub fn pr_of_branch(
    board: &[Item],
    origin: &github::Repo,
    upstream: Option<&github::Repo>,
    branch: &str,
) -> Option<(u64, github::Repo)> {
    let find = |repo: &github::Repo, from_fork: bool| {
        board
            .iter()
            .filter_map(|item| {
                let pr = item.data.get("pr")?;
                let cross = pr.get("cross")?.as_bool()?;
                let head_owner = pr.get("headOwner")?.as_str()?;
                let from = if from_fork {
                    cross && head_owner.eq_ignore_ascii_case(&origin.owner)
                } else {
                    !cross
                };
                (from
                    && item.group.as_deref() != Some("Merged")
                    && pr.get("repo")?.as_str()? == repo.to_string()
                    && pr.get("branch")?.as_str()? == branch)
                    .then(|| pr.get("number")?.as_u64())
                    .flatten()
            })
            .max()
            .map(|number| (number, repo.clone()))
    };
    find(origin, false).or_else(|| find(upstream?, true))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_branch_s_open_pr_is_found_on_the_board() {
        let card = |number: u64, repo: &str, branch: &str, state: &str, head: &str| {
            item_of(
                &json!({ "number": number, "url": format!("https://github.com/{repo}/pull/{number}"),
                    "title": "t", "state": state, "headRefName": branch,
                    "isCrossRepository": !repo.starts_with(&format!("{head}/")),
                    "headRepositoryOwner": { "login": head },
                    "repository": { "nameWithOwner": repo } }),
            )
            .unwrap()
        };
        let board = vec![
            card(1, "me/app", "old", "MERGED", "me"),
            card(2, "up/app", "fix", "OPEN", "me"),
            card(3, "me/app", "other", "OPEN", "me"),
            card(4, "up/app", "main", "OPEN", "me"),
            card(6, "me/app", "other", "OPEN", "me"),
            card(5, "me/app", "other", "OPEN", "me"),
        ];
        let me = github::Repo {
            owner: "me".into(),
            name: "app".into(),
        };
        let up = github::Repo {
            owner: "up".into(),
            name: "app".into(),
        };
        assert_eq!(
            pr_of_branch(&board, &me, Some(&up), "fix"),
            Some((2, up.clone())),
            "from my fork, in the project upstream names"
        );
        assert_eq!(pr_of_branch(&board, &me, None, "fix"), None);
        assert_eq!(pr_of_branch(&board, &me, None, "old"), None, "merged");
        assert_eq!(
            pr_of_branch(&board, &me, None, "other"),
            Some((6, me.clone())),
            "the newest of a branch's PRs"
        );
        assert_eq!(
            pr_of_branch(&board, &up, None, "main"),
            None,
            "a clone of the project itself on main isn't my fork's main"
        );
    }

    fn pr(number: u64, extra: Value) -> Value {
        let mut pr = json!({
            "number": number, "title": format!("PR {number}"),
            "url": format!("https://github.com/acme/w/pull/{number}"),
            "isDraft": false, "state": "OPEN", "reviewDecision": null, "mergedAt": null,
            "repository": { "nameWithOwner": "acme/w" }, "mergeQueueEntry": null,
            "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "state": "SUCCESS" } } }] }
        });
        for (k, v) in extra.as_object().unwrap() {
            pr[k] = v.clone();
        }
        pr
    }

    #[test]
    fn each_pr_goes_in_the_column_for_where_it_stands() {
        // lib/sidebar's "the PR board puts each PR in the column for where
        // it stands".
        let failing = json!({ "commits": { "nodes": [{ "commit": { "statusCheckRollup": { "state": "FAILURE" } } }] } });
        let items = board_from(&[
            pr(1, json!({ "isDraft": true })),
            pr(2, failing),
            pr(3, json!({ "reviewDecision": "CHANGES_REQUESTED" })),
            pr(4, json!({ "reviewDecision": "APPROVED" })),
            pr(
                5,
                json!({ "reviewDecision": "APPROVED", "mergeQueueEntry": { "position": 2 } }),
            ),
            pr(
                6,
                json!({ "state": "MERGED", "mergedAt": "2026-10-20T10:00:00Z" }),
            ),
            pr(
                7,
                json!({ "state": "MERGED", "mergedAt": "2026-10-21T10:00:00Z" }),
            ),
            pr(2, json!({})),
        ]);
        let laid: Vec<(String, String)> = items
            .iter()
            .map(|i| (i.group.clone().unwrap(), i.title.clone()))
            .collect();
        let want = [
            ("Draft", "#1 PR 1"),
            ("In review", "#2 PR 2"),
            ("Changes asked", "#3 PR 3"),
            ("Approved", "#4 PR 4"),
            ("Landing", "#5 PR 5"),
            ("Merged", "#7 PR 7"),
            ("Merged", "#6 PR 6"),
        ];
        assert_eq!(
            laid,
            want.map(|(g, t)| (g.to_string(), t.to_string())),
            "a PR listed twice once, merged ones newest first"
        );
        assert_eq!(
            (items[1].detail.as_str(), items[1].state),
            ("w · ✗ checks", State::Attention)
        );
        assert_eq!(
            (items[2].detail.as_str(), items[2].state),
            ("w · ✓ checks · changes requested", State::Attention)
        );
        assert_eq!(items[4].detail, "w · ✓ checks · queue 2");
        assert_eq!(items[4].data["place"], "GitHub's, 2nd");
        assert_eq!(
            (
                items[4].data["checks"].as_str(),
                items[4].data["meta"].as_str()
            ),
            (Some("success"), Some("w · queue 2"))
        );
        assert_eq!(items[1].data["checks"], "failure");
        assert_eq!(items[5].state, State::Idle);
        assert_eq!(items[0].data["pr"]["number"], 1);
    }

    #[test]
    fn changes_asked_for_have_a_column_and_the_card_its_reviewers_and_description() {
        let items = board_from(&[
            pr(1, json!({})),
            pr(
                2,
                json!({
                    "reviewDecision": "CHANGES_REQUESTED",
                    "author": { "login": "ana" }, "additions": 214, "deletions": 88,
                    "commitCount": { "totalCount": 3 }, "body": "Lay it out.",
                    "reviewRequests": { "nodes": [{ "requestedReviewer": { "login": "sam" } }, { "requestedReviewer": { "name": "core" } }] },
                    "latestReviews": { "nodes": [{ "author": { "login": "ben" } }, { "author": { "login": "sam" } }] },
                    "latestOpinionatedReviews": { "nodes": [{ "state": "APPROVED", "author": { "login": "ben" } }] }
                }),
            ),
            pr(3, json!({ "reviewDecision": "APPROVED" })),
        ]);
        let groups: Vec<_> = items.iter().map(|i| i.group.clone().unwrap()).collect();
        assert_eq!(groups, ["In review", "Changes asked", "Approved"]);
        let d = &items[1].data;
        assert_eq!(d["reviewers"], "sam, core, ben");
        assert_eq!(d["asked"], json!(["sam", "core"]));
        assert_eq!(d["approvedBy"], json!(["ben"]));
        assert_eq!(
            (
                &d["author"],
                &d["commits"],
                &d["additions"],
                &d["deletions"],
                &d["body"]
            ),
            (
                &json!("ana"),
                &json!(3),
                &json!(214),
                &json!(88),
                &json!("Lay it out.")
            )
        );
    }

    #[test]
    fn merged_prs_are_searched_for_only_every_ten_minutes_keeping_the_last_answer_between() {
        // lib/sidebar's "the PR board searches for merged PRs only every ten
        // minutes, keeping the last answer between".
        let scope = scope_of(&["acme/board".to_string()]);
        assert_eq!(scope, "repo:acme/board");
        let now = "2026-10-29T12:00:00Z"
            .parse::<jiff::Timestamp>()
            .unwrap()
            .as_millisecond();
        let mut board = Board::default();
        assert!(board.wants_merged(&scope, now));
        let merged = pr(
            2,
            json!({ "state": "MERGED", "mergedAt": "2026-10-28T00:00:00Z" }),
        );
        board.take(&scope, now, vec![pr(1, json!({}))], Some(vec![merged]));
        assert!(
            !board.wants_merged(&scope, now + 60_000),
            "a minute later, only the open PRs"
        );
        let items = board.take(&scope, now + 60_000, vec![pr(1, json!({}))], None);
        assert!(
            items.iter().any(|i| i.title.contains("PR 2")),
            "the merged PR stays on the board"
        );
        assert!(
            board.wants_merged(&scope, now + MERGED_EVERY.as_millis() as i64),
            "ten minutes on, merged again"
        );
        assert!(
            board.wants_merged("repo:acme/other", now + 60_000),
            "and when the repositories change"
        );
    }
}

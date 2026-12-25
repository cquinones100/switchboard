//! The Reopen view's rows as the protocol gives them: the closed tabs, the
//! past sessions and the worktrees no tab has open, a group each (board 257)
//! rather than under a terminal's days, with what reopening each brings back
//! from the row's own data (src/usage/reopen.rs), and a closed tab's last
//! screen, read from its file only once it is asked for.

use serde_json::Value;
use switchboard_protocol as wire;
use switchboard_protocol::action::Target;
use switchboard_protocol::server::Reply;
use switchboard_protocol::state as is;
use switchboard_protocol::{ItemId, RequestId};

use super::ConnectionId;
use super::limits::Audience;
use crate::items::Item;
use crate::mission::views::View;
use crate::mux::server::Server;
use crate::paths;
use crate::usage::{reopen, reopen_view, shots};

const NO_SCREEN: &str = "Its last screen wasn't kept.";

fn title(kind: is::Reopened) -> &'static str {
    match kind {
        is::Reopened::Tab => "Closed Tabs",
        is::Reopened::Session => "Past Sessions",
        is::Reopened::Worktree | is::Reopened::MergedWorktree | is::Reopened::MergedWorktrees => {
            "Worktrees"
        }
    }
}

fn kind_of(item: &Item) -> Option<is::Reopened> {
    let is_merged = || reopen::of(item).is_some_and(|r| r["merged"] == true);
    Some(match reopen::kind_of(item) {
        reopen::TAB => is::Reopened::Tab,
        reopen::SESSION => is::Reopened::Session,
        reopen::WORKTREE if is_merged() => is::Reopened::MergedWorktree,
        reopen::WORKTREE => is::Reopened::Worktree,
        reopen::MERGED => is::Reopened::MergedWorktrees,
        _ => return None,
    })
}

/// The view's rows by what each is, those of a kind in the view's order.
pub(super) fn groups(view: &View) -> Vec<(&'static str, Vec<&Item>)> {
    let kinds = [
        is::Reopened::Tab,
        is::Reopened::Session,
        is::Reopened::Worktree,
    ];
    let grouped = kinds.map(title).into_iter().map(|named| {
        let items = view.data.items.iter();
        let its = items.filter(|i| kind_of(i).is_some_and(|kind| title(kind) == named));
        (named, its.collect::<Vec<&Item>>())
    });
    grouped.filter(|(_, items)| !items.is_empty()).collect()
}

/// How many there are of each, the merged worktrees left out as a terminal's
/// heading leaves them out.
pub(super) fn line(groups: &[(&str, Vec<&Item>)]) -> String {
    let items = || groups.iter().flat_map(|(_, items)| items);
    let count = |kind| items().filter(|i| kind_of(i) == Some(kind)).count();
    let said = |n: usize, one: &str, rest: &str| {
        (n > 0).then(|| format!("{n} {one}{}{rest}", if n == 1 { "" } else { "s" }))
    };
    let parts = [
        said(count(is::Reopened::Tab), "closed tab", ""),
        said(count(is::Reopened::Session), "past session", ""),
        said(count(is::Reopened::Worktree), "worktree", " with no tab"),
        said(count(is::Reopened::MergedWorktree), "merged worktree", ""),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(" · ")
}

/// What a row brings back, none for any other view's item.
pub(super) fn about(item: &Item) -> Option<is::Reopens> {
    let kind = kind_of(item)?;
    let row = reopen::of(item)?;
    let text = |key: &str| {
        let text = row[key].as_str().filter(|t| !t.is_empty());
        text.map(str::to_string)
    };
    let is_line = kind == is::Reopened::MergedWorktrees;
    // A worktree's row has where its PR and its commits stand instead.
    let stands: Vec<String> = ["outcome", "pr", "commits"]
        .into_iter()
        .filter_map(text)
        .collect();
    let turns = row["turns"].as_u64();
    Some(is::Reopens {
        kind,
        directory: text("dir").unwrap_or_default(),
        branch: text("branch"),
        prompt: text("prompt"),
        outcome: (!stands.is_empty()).then(|| stands.join(" · ")),
        opened: row["opened"].as_i64().filter(|at| *at > 0),
        turns: turns.and_then(|n| u32::try_from(n).ok()),
        brings_back: if is_line {
            String::new()
        } else {
            reopen::brings_back(row)
        },
        has_screen: screen_of(row).is_some(),
    })
}

fn screen_of(row: &Value) -> Option<&str> {
    row["screen"].as_str()
}

impl Server {
    /// Answers with a closed tab's last lines with words, as a terminal's
    /// pane shows them, but all that were kept.
    pub(super) fn last_screen(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        request: RequestId,
        item: ItemId,
    ) -> Result<Option<Reply>, String> {
        if audience == Audience::Phone {
            return Err("The phone isn't sent that.".into());
        }
        let on = Target::Item {
            view: wire::ViewId(reopen_view::ID.key().into()),
            item,
        };
        let (_, item) = self.menu_of(audience, &on)?;
        let row = item.as_ref().and_then(reopen::of);
        let name = row.and_then(screen_of).ok_or(NO_SCREEN)?.to_string();
        let state = paths::state_dir();
        self.frontend_reads(to, request, move || {
            let shot = shots::read(&state, &name).ok_or(NO_SCREEN)?;
            let lines = shot.last_words(shots::TEXT_LINES);
            Ok(Reply::LastScreen {
                lines: lines.into_iter().map(str::to_string).collect(),
            })
        });
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn row(id: &str, reopen: Value) -> Item {
        Item::new(id, id).data(json!({ "reopen": reopen }))
    }

    #[test]
    fn the_rows_are_grouped_and_counted_by_what_each_is() {
        let view = View {
            id: reopen_view::ID,
            title: "Reopen".into(),
            data: crate::items::ViewData {
                items: vec![
                    Item::new("heading:Today", "Today").data(json!({ "header": true })),
                    row(
                        "tab",
                        json!({ "kind": "tab", "dir": "~/web", "branch": "billing",
                            "prompt": "Put the price in the title", "outcome": "tests failed",
                            "opened": 1700, "turns": 41, "session": "s", "screen": "1.json" }),
                    ),
                    row(
                        "session",
                        json!({ "kind": "session", "dir": "~/web", "prompt": "" }),
                    ),
                    row("older tab", json!({ "kind": "tab", "dir": "~/cli" })),
                    row(
                        "tree",
                        json!({ "kind": "worktree", "dir": "~/trees/a", "pr": "PR 41 · approved",
                            "commits": "2 commits to push" }),
                    ),
                    row("fold", json!({ "kind": "merged", "count": 1 })),
                    row(
                        "merged",
                        json!({ "kind": "worktree", "merged": true, "dir": "~/trees/b" }),
                    ),
                ],
                ..Default::default()
            },
            loaded: true,
        };
        let groups = groups(&view);
        let ids: Vec<(&str, Vec<&str>)> = groups
            .iter()
            .map(|(title, items)| (*title, items.iter().map(|i| i.id.as_str()).collect()))
            .collect();
        let expected = [
            ("Closed Tabs", vec!["tab", "older tab"]),
            ("Past Sessions", vec!["session"]),
            ("Worktrees", vec!["tree", "fold", "merged"]),
        ];
        assert_eq!(ids, expected);
        assert_eq!(
            line(&groups),
            "2 closed tabs · 1 past session · 1 worktree with no tab · 1 merged worktree"
        );
        let tab = about(groups[0].1[0]).unwrap();
        assert_eq!(
            tab,
            is::Reopens {
                kind: is::Reopened::Tab,
                directory: "~/web".into(),
                branch: Some("billing".into()),
                prompt: Some("Put the price in the title".into()),
                outcome: Some("tests failed".into()),
                opened: Some(1700),
                turns: Some(41),
                brings_back: "a tab in ~/web, named as it was, with its Claude resumed".into(),
                has_screen: true,
            }
        );
        let trees = &groups[2].1;
        let tree = about(trees[0]).unwrap();
        assert_eq!(
            tree.outcome.as_deref(),
            Some("PR 41 · approved · 2 commits to push")
        );
        assert_eq!(about(trees[1]).unwrap().brings_back, "");
        assert_eq!(about(&view.data.items[0]), None);
    }
}

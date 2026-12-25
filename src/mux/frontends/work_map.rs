//! The Work map as a frontend draws it (board 269): its items under their
//! repositories, each with the branch, the PR and the use of the work it is
//! (`MapWork`), from the rows mission control's own has (`views::work_map`) and
//! what the lookups last said of its PR.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde_json::Value;
use switchboard_protocol as wire;
use switchboard_protocol::state as is;
use switchboard_protocol::work_map as map;

use super::limits::Audience;
use crate::facts::{Landing, PrFacts, PrState};
use crate::items::{Item, Target};
use crate::mission::history;
use crate::mission::views::{self, View};
use crate::mux::server::Server;
use crate::settings::{self, Key};
use crate::sidebar::model::{MergeState, TabModel};
use crate::sidebar::text::ordinal;
use crate::sources::Sources;
use crate::tabs::prs::TabPr;

fn counted(n: usize, thing: &str, things: &str) -> String {
    format!("{n} {}", if n == 1 { thing } else { things })
}

fn words(value: &Value) -> Option<String> {
    let words = value.as_str().filter(|w| !w.is_empty());
    words.map(str::to_string)
}

/// What a tab's model leaves out of its PR.
#[derive(Default)]
struct Further {
    is_draft: bool,
    landing: Option<Landing>,
}

/// Where a PR stands, by what is yours to do first.
fn pr_stands(facts: &TabModel, further: &Further) -> (String, is::ItemState) {
    use is::ItemState::{Failed, Idle, NeedsYou, Passed, Working};
    let landing = is::ItemState::Landing;
    let in_line = |p: u32| format!("{} in the queue", ordinal(p));
    if facts.merge == Some(MergeState::Merged) {
        return ("Merged".into(), Passed);
    }
    // Switchboard's own queue, which GitHub knows nothing of.
    if let Some(l) = further.landing {
        let words = if l.holding {
            "Landing".into()
        } else {
            in_line(l.line)
        };
        return (words, landing);
    }
    if facts.merge == Some(MergeState::Queued) {
        let place = facts.position.filter(|p| *p > 0);
        return (place.map_or("In the queue".into(), in_line), landing);
    }
    if facts.pr_state == Some(PrState::Closed) {
        return ("Closed".into(), Idle);
    }
    if facts.review.as_deref() == Some("CHANGES_REQUESTED") {
        return ("Changes asked".into(), NeedsYou);
    }
    if let Some(c) = facts.checks {
        if c.fail > 0 {
            let checks = if c.fail == 1 { "check" } else { "checks" };
            return (format!("{} {checks} failing", c.fail), Failed);
        }
        if c.pending > 0 {
            let all = c.pass + c.pending;
            return (format!("{} of {all} checks", c.pass), Working);
        }
    }
    if facts.pr_state.is_none() {
        return ("Not known".into(), Idle);
    }
    if further.is_draft {
        return ("Draft".into(), Idle);
    }
    if facts.review.as_deref() == Some("APPROVED") {
        return ("Approved".into(), Passed);
    }
    ("Open".into(), Passed)
}

fn work_of(
    item: &Item,
    facts: Option<&TabModel>,
    further: &Further,
    used_at: Option<i64>,
) -> map::MapWork {
    let data = &item.data;
    let count = |of: &str| {
        let n = data["counts"][of].as_u64()?;
        u32::try_from(n).ok()
    };
    let pr = facts.and_then(|facts| {
        let number = facts.pr?;
        let (words, state) = pr_stands(facts, further);
        Some(map::WorkPr {
            number,
            words,
            state,
        })
    });
    map::MapWork {
        repository: words(&data["repo"]).unwrap_or_default(),
        worktree: words(&data["tree"]),
        branch: words(&data["worktree"]).unwrap_or_default(),
        place: words(&data["place"]).unwrap_or_default(),
        counts: data["counts"].is_object().then(|| map::BranchCounts {
            ahead: count("ahead"),
            to_push: count("toPush"),
        }),
        pr,
        ticket: None,
        prompt: words(&data["prompt"]).unwrap_or_default(),
        used_at,
        merged: data["merged"] == true,
    }
}

/// Each worktree's ticket, which only the first of its rows names.
fn tickets_of(items: &[Item]) -> HashMap<String, String> {
    let named = items.iter();
    let named = named.filter_map(|i| Some((words(&i.data["tree"])?, words(&i.data["ticket"])?)));
    named.collect()
}

/// Lists the items under their repositories, each heading of the view's one,
/// and says how much work there is but what has merged.
fn under_repositories(seen: &mut is::View, view: &View) {
    let headings = view.data.items.iter().filter(|i| views::is_repo_heading(i));
    let repositories: Vec<map::WorkRepository> = headings
        .map(|heading| map::WorkRepository {
            key: views::repo_key(heading).unwrap_or_default().to_string(),
            name: heading.title.clone(),
            place: words(&heading.data["place"]),
            lands: words(&heading.data["lands"]),
        })
        .collect();
    let mut under: HashMap<String, Vec<is::Item>> = HashMap::new();
    for item in seen.groups.drain(..).flat_map(|g| g.items) {
        let key = item.mapped.as_ref().map(|w| w.repository.clone());
        under.entry(key.unwrap_or_default()).or_default().push(item);
    }
    let groups = repositories.iter().map(|repository| is::ItemGroup {
        title: repository.name.clone(),
        heading: None,
        item: None,
        is_folded: false,
        items: under.remove(&repository.key).unwrap_or_default(),
    });
    seen.groups = groups.collect();
    let items = seen.groups.iter().flat_map(|g| &g.items);
    let work: Vec<(&is::Item, &map::MapWork)> = items
        .filter_map(|i| Some((i, i.mapped.as_ref()?)))
        .filter(|(_, work)| !work.merged)
        .collect();
    let trees: HashSet<&String> = work
        .iter()
        .filter_map(|(_, w)| w.worktree.as_ref())
        .collect();
    let tabs = work.iter().filter(|(i, _)| i.tab.is_some()).count();
    let in_one = repositories.iter().filter(|r| r.place.is_some()).count();
    if view.loaded && !work.is_empty() {
        seen.line = [
            counted(in_one, "repository", "repositories"),
            counted(trees.len(), "worktree", "worktrees"),
            counted(tabs, "tab", "tabs"),
        ]
        .join(" · ");
    }
    seen.holds = Some(is::ViewHolds::WorkMap { repositories });
}

impl Server {
    /// Gives the Work map's items the work they are.
    pub(super) fn tell_work_map(&self, seen: &mut is::View, view: &View) {
        let tabs = self.sidebar_all_tabs();
        let is_github_on = settings::is_on(Key::GITHUB);
        let rows = view.data.items.iter();
        let rows: HashMap<String, &Item> = rows.map(|i| (history::own_id(i), i)).collect();
        let tickets = tickets_of(&view.data.items);
        let sources = self.part::<Sources>();
        let further = |pr: Option<&PrFacts>| Further {
            is_draft: pr.is_some_and(|p| p.draft),
            landing: pr.and_then(|p| sources.landing_of(p)),
        };
        for told in seen.groups.iter_mut().flat_map(|g| &mut g.items) {
            let Some(item) = rows.get(&told.id.0) else {
                continue;
            };
            let when = item.data["when"].as_i64().map(|secs| secs * 1000);
            match &item.target {
                Target::Tab(id) => {
                    let tab = tabs.iter().find(|t| t.id == *id);
                    let turned = tab.and_then(|t| t.turn.as_ref()?.at);
                    let pr = self.pr_of_tab(Audience::Full, *id);
                    // One whose worktree is gone has its PR by its branch.
                    let read = pr.and_then(|pr| self.tab_pr_facts(&pr));
                    let further = further(read.or_else(|| sources.facts.get(id)?.pr.as_ref()));
                    let facts = tab.filter(|_| is_github_on);
                    told.mapped = Some(work_of(item, facts, &further, turned));
                    told.pr = self.frontend_pr_of(*id);
                }
                Target::Dir(dir) => {
                    let pr = sources.untabbed_pr(Path::new(dir));
                    let further = further(pr);
                    let facts = views::stand_in(pr);
                    told.mapped = Some(work_of(item, Some(&facts), &further, when));
                    let pr = pr.map(|p| format!("{}#{}", p.repo, p.number));
                    let pr = pr.and_then(|pr| TabPr::parse(&pr));
                    told.pr = pr.map(|pr| wire::PrId(pr.key()));
                }
                Target::Url(_) | Target::None => {}
            }
            if let Some(work) = &mut told.mapped {
                let its = work.worktree.as_ref().and_then(|tree| tickets.get(tree));
                work.ticket = its.cloned();
            }
        }
        under_repositories(seen, view);
    }
}

#[cfg(test)]
mod tests {
    use super::super::views::view_of;
    use super::*;
    use crate::facts::Checks;
    use crate::items::ViewData;
    use crate::mission::views::{MapFacts, Worktree, work_map};
    use crate::mission::work_map_view;
    use crate::mux::TabId;
    use std::path::PathBuf;

    fn tree(path: &str, branch: &str) -> Worktree {
        Worktree {
            path: PathBuf::from(path),
            branch: Some(branch.into()),
            main: path == "/r",
            repo: PathBuf::from("/r"),
        }
    }

    fn tab(id: u32, path: &str) -> TabModel {
        let mut tab = TabModel::new(TabId(id), id as usize, "work");
        tab.path = Some(PathBuf::from(path));
        tab
    }

    #[test]
    fn each_repository_lists_its_work_and_the_line_counts_it() {
        let tabs = [tab(1, "/r/a"), tab(2, "/r/a"), tab(3, "/elsewhere")];
        let trees = [tree("/r", "main"), tree("/r/a", "a"), tree("/r/b", "b")];
        let items = work_map(&tabs, &trees, &[], &|_| None, &MapFacts::default());
        let view = View {
            id: work_map_view::ID,
            title: "Work map".into(),
            data: ViewData {
                items,
                at: Some(1),
                ..ViewData::default()
            },
            loaded: true,
        };
        let mut seen = view_of(Audience::Full, &view, None, Vec::new(), &|_, _| Vec::new());
        let rows = view.data.items.iter();
        let rows: HashMap<String, &Item> = rows.map(|i| (history::own_id(i), i)).collect();
        for item in seen.groups.iter_mut().flat_map(|g| &mut g.items) {
            item.mapped = Some(work_of(rows[&item.id.0], None, &Further::default(), None));
        }
        under_repositories(&mut seen, &view);
        assert_eq!(
            (seen.title.as_str(), seen.heading.as_str()),
            ("Map", "Work")
        );
        assert_eq!(seen.line, "1 repository · 2 worktrees · 3 tabs");
        let listed = seen
            .groups
            .iter()
            .map(|g| (g.title.as_str(), g.items.len()));
        assert_eq!(listed.collect::<Vec<_>>(), [("r", 3), ("Other tabs", 1)]);
        let in_a = seen.groups[0]
            .items
            .iter()
            .filter_map(|i| i.mapped.as_ref());
        let in_a = in_a.filter(|w| w.worktree.as_deref() == Some("/r/a"));
        assert_eq!(in_a.count(), 2, "two tabs in one worktree share it");
        let alone = seen.groups[1].items[0].mapped.as_ref().unwrap();
        assert_eq!(
            (&alone.worktree, alone.branch.as_str()),
            (&None, "elsewhere")
        );
    }

    #[test]
    fn every_tab_in_a_worktree_has_its_ticket() {
        let mut items = vec![Item::default(), Item::default()];
        items[0].data = serde_json::json!({ "tree": "/r/a", "ticket": "ABC-12" });
        items[1].data = serde_json::json!({ "tree": "/r/a", "ticket": "" });
        assert_eq!(tickets_of(&items)["/r/a"], "ABC-12");
        items.reverse();
        assert_eq!(tickets_of(&items)["/r/a"], "ABC-12");
    }

    #[test]
    fn a_pr_says_what_is_yours_to_do_first() {
        let none = Further::default();
        let draft = Further {
            is_draft: true,
            ..Further::default()
        };
        let mut pr = tab(1, "/r/a");
        assert_eq!(
            pr_stands(&pr, &none).0,
            "Not known",
            "GitHub hasn't answered"
        );
        pr.pr_state = Some(PrState::Open);
        assert_eq!(
            pr_stands(&pr, &none),
            ("Open".into(), is::ItemState::Passed)
        );
        pr.review = Some("APPROVED".into());
        assert_eq!(pr_stands(&pr, &none).0, "Approved");
        let checks = |pass, fail, pending| {
            Some(Checks {
                pass,
                fail,
                pending,
            })
        };
        assert_eq!(
            pr_stands(&pr, &draft),
            ("Draft".into(), is::ItemState::Idle)
        );
        pr.checks = checks(3, 0, 2);
        let running = ("3 of 5 checks".into(), is::ItemState::Working);
        assert_eq!(pr_stands(&pr, &none), running);
        pr.checks = checks(3, 1, 1);
        assert_eq!(pr_stands(&pr, &none).0, "1 check failing");
        pr.review = Some("CHANGES_REQUESTED".into());
        assert_eq!(pr_stands(&pr, &none).0, "Changes asked");
        (pr.merge, pr.position) = (Some(MergeState::Queued), Some(2));
        assert_eq!(pr_stands(&pr, &none).0, "2nd in the queue");
        (pr.merge, pr.position) = (None, None);
        let ours = |holding, line| Further {
            landing: Some(Landing { holding, line }),
            ..Further::default()
        };
        let third = ("3rd in the queue".into(), is::ItemState::Landing);
        assert_eq!(pr_stands(&pr, &ours(false, 3)), third);
        assert_eq!(pr_stands(&pr, &ours(true, 1)).0, "Landing");
        pr.merge = Some(MergeState::Merged);
        assert_eq!(pr_stands(&pr, &ours(true, 1)).0, "Merged");
    }
}

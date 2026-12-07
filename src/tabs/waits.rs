//! What a tab waits on (boards 205 to 207): the tabs whose work it has to
//! wait for, kept as its `@tab_waits_on` option, saved with the layout and
//! carried through an upgrade as every tab option is. Each is the tab's ID,
//! with the PR it is bound to once it has one: the PR that tab followed
//! when the dependency was set, else the first it follows afterwards. A
//! dependency is done once that PR merged, as GitHub reports it, or the
//! tab closed, and is taken off then (`Server::tab_waits_settle`), so what
//! is kept is only what is still to come.
//!
//! A value is the dependencies separated by spaces, each `@<tab>` or
//! `@<tab>=<owner>/<name>#<n>`; anything unreadable is left out.

use std::collections::{HashMap, HashSet};

use super::prs::TabPr;
use crate::mux::TabId;

/// The tab option a tab's dependencies are kept in.
pub const OPTION: &str = "@tab_waits_on";

/// One tab waited on, and the PR whose merge finishes it once bound.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dep {
    pub tab: TabId,
    pub pr: Option<TabPr>,
}

/// The dependencies a value lists, each tab once.
pub fn read(value: &str) -> Vec<Dep> {
    let mut deps: Vec<Dep> = Vec::new();
    for word in value.split_whitespace() {
        let (tab, pr) = match word.split_once('=') {
            Some((tab, pr)) => (tab, TabPr::parse(pr)),
            None => (word, None),
        };
        let Ok(tab) = tab.parse::<TabId>() else {
            continue;
        };
        if !deps.iter().any(|d| d.tab == tab) {
            deps.push(Dep { tab, pr });
        }
    }
    deps
}

/// The value that keeps `deps`, read back by `read`; empty for none.
pub fn write(deps: &[Dep]) -> String {
    deps.iter()
        .map(|d| match d.pr.as_ref().filter(|p| p.repo.is_some()) {
            Some(pr) => format!("{}={}", d.tab, pr.key()),
            None => d.tab.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether `tab` waiting on `on` would make a loop: `on` is `tab`, or
/// waits on it, through others too, as `waits` says each tab waits.
pub fn would_loop(waits: &HashMap<TabId, Vec<TabId>>, tab: TabId, on: TabId) -> bool {
    let mut seen: HashSet<TabId> = HashSet::new();
    let mut next = vec![on];
    while let Some(t) = next.pop() {
        if t == tab {
            return true;
        }
        if seen.insert(t) {
            next.extend(waits.get(&t).into_iter().flatten().copied());
        }
    }
    false
}

/// A value from a saved layout with its tabs given the IDs `moved` gives
/// them, any tab not in the save (`saved`, by the IDs it was saved with)
/// left out.
pub fn remap(value: &str, saved: &HashSet<TabId>, moved: &HashMap<TabId, TabId>) -> String {
    let deps: Vec<Dep> = read(value)
        .into_iter()
        .filter(|d| saved.contains(&d.tab))
        .map(|d| Dep {
            tab: moved.get(&d.tab).copied().unwrap_or(d.tab),
            pr: d.pr,
        })
        .collect();
    write(&deps)
}

/// What is said once tab `by` is done (`how`: `merged`, `closed`) and
/// lets the tabs numbered `freed` go on: "Tabs 14 and 16 no longer wait:
/// tab 12 merged".
pub fn let_go_words(freed: &[usize], by: usize, how: &str) -> String {
    let mut numbers: Vec<String> = freed.iter().map(ToString::to_string).collect();
    let (tabs, wait) = if numbers.len() == 1 {
        ("Tab", "waits")
    } else {
        ("Tabs", "wait")
    };
    let last = numbers.pop().unwrap_or_default();
    let named = if numbers.is_empty() {
        last
    } else {
        format!("{} and {last}", numbers.join(", "))
    };
    format!("{tabs} {named} no longer {wait}: tab {by} {how}.")
}

/// A save given new tab IDs (`moved`, each tab's new one by its old one):
/// what each of its tabs waits on follows them, a tab not in the save left
/// out.
pub fn remap_saved(saved: &mut crate::mux::persist::Saved, moved: &HashMap<TabId, TabId>) {
    let back: HashMap<TabId, TabId> = moved.iter().map(|(old, new)| (*new, *old)).collect();
    let tabs = saved.sessions.iter_mut().flat_map(|s| &mut s.tabs);
    let tabs: Vec<_> = tabs.collect();
    let in_save: HashSet<TabId> = tabs
        .iter()
        .map(|t| back.get(&t.id).copied().unwrap_or(t.id))
        .collect();
    for t in tabs {
        if let Some(v) = t.opts.get_mut(OPTION) {
            *v = remap(v, &in_save, moved);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pr(text: &str) -> Option<TabPr> {
        TabPr::parse(text)
    }

    #[test]
    fn a_value_reads_back_as_written_each_tab_once() {
        let deps = vec![
            Dep {
                tab: TabId(12),
                pr: pr("acme/shop#318"),
            },
            Dep {
                tab: TabId(15),
                pr: None,
            },
        ];
        let value = write(&deps);
        assert_eq!(value, "@12=acme/shop#318 @15");
        assert_eq!(read(&value), deps);
        assert_eq!(
            read("@12 @12=acme/shop#1 nonsense @x"),
            vec![Dep {
                tab: TabId(12),
                pr: None
            }]
        );
    }

    #[test]
    fn a_loop_is_found_through_the_tabs_between() {
        let waits: HashMap<TabId, Vec<TabId>> =
            [(TabId(14), vec![TabId(12)]), (TabId(12), vec![TabId(15)])].into();
        assert!(would_loop(&waits, TabId(15), TabId(14)));
        assert!(would_loop(&waits, TabId(12), TabId(14)));
        assert!(would_loop(&waits, TabId(3), TabId(3)));
        assert!(!would_loop(&waits, TabId(16), TabId(14)));
    }

    #[test]
    fn letting_tabs_go_names_each_once_in_one_sentence() {
        assert_eq!(
            let_go_words(&[14], 12, "merged"),
            "Tab 14 no longer waits: tab 12 merged."
        );
        assert_eq!(
            let_go_words(&[14, 16, 18], 15, "closed"),
            "Tabs 14, 16 and 18 no longer wait: tab 15 closed."
        );
    }

    #[test]
    fn a_restored_value_follows_the_tabs_new_ids_and_drops_one_not_saved() {
        let saved: HashSet<TabId> = [TabId(1), TabId(2)].into();
        let moved: HashMap<TabId, TabId> = [(TabId(1), TabId(7))].into();
        assert_eq!(
            remap("@1=acme/shop#5 @2 @9", &saved, &moved),
            "@7=acme/shop#5 @2"
        );
    }
}

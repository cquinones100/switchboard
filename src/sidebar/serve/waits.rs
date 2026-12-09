//! A tab waiting on another (boards 205 to 207): "Wait on another tab…" in
//! a tab's menu, and M-p's "Make this tab wait on another…", open a picker
//! of the other open tabs; the one chosen is kept in the tab's
//! `@tab_waits_on` (`tabs::waits`) with the PR it follows, and the tab is
//! filed under Waiting on a tab (`model::waiting`) until each tab it waits
//! on is done: that PR merged, as the PR lookups report it, or the tab
//! closed. `tab_waits_settle` binds a dependency on a tab with no PR yet to
//! the first PR it follows and drops the done ones, on each pass and each
//! answer of the PR lookup; `tab_waits_closed` drops a closing tab from
//! every tab that waits on it. Each says once which tabs it lets go on.

use std::collections::HashMap;

use super::super::model::{self, Rules};
use crate::mux::TabId;
use crate::mux::server::{ClientId, Server};
use crate::settings;
use crate::settings::Key;
use crate::sidebar::Sidebar;
use crate::sources::PrKey;
use crate::sources::Sources;
use crate::tabs::prs::TabPr;
use crate::tabs::waits::{self, Dep};
use crate::ui::menu::{Menu, MenuOption};

impl Server {
    /// What a tab waits on, as its `@tab_waits_on` keeps it.
    pub(crate) fn tab_waits(&self, tab: TabId) -> Vec<Dep> {
        self.tabs
            .get(&tab)
            .and_then(|t| t.opts.get(waits::OPTION))
            .map(|v| waits::read(v))
            .unwrap_or_default()
    }

    /// Keeps `deps` as what the tab waits on, the option gone with none.
    fn set_tab_waits(&mut self, tab: TabId, deps: &[Dep]) {
        if let Some(t) = self.tabs.get_mut(&tab) {
            if deps.is_empty() {
                t.opts.remove(waits::OPTION);
            } else {
                t.opts.insert(waits::OPTION.into(), waits::write(deps));
            }
        }
    }

    /// The numbers of the open tabs `tab` waits on that aren't done yet,
    /// lowest first, for its rows and its menu.
    pub(crate) fn tab_waits_numbers(&self, tab: TabId) -> Vec<usize> {
        let mut numbers: Vec<usize> = self
            .tab_waits(tab)
            .iter()
            .filter(|d| !self.tab_dep_done(d))
            .map(|d| self.tab_number(d.tab))
            .filter(|n| *n > 0)
            .collect();
        numbers.sort_unstable();
        numbers
    }

    /// The PR a dependency on `tab` is bound to now: its current PR, in the
    /// PR's own repository or, where that is unset (a `wtpr` checkout), the
    /// one its PR lookup uses, its directory's origin; `None` while it
    /// follows none, or its repository isn't known yet.
    fn tab_pr_to_bind(&self, tab: TabId) -> Option<TabPr> {
        let pr = self.tab_current_pr(tab)?;
        // Origin's only where it is the one repository its PRs are looked
        // for in: in a fork's clone, upstream's may be the one, so it waits
        // for the lookup to say.
        let lone_origin = |p: &std::path::Path| {
            let sources = self.part::<Sources>();
            let repos = sources.repos_kept(p)?;
            (repos.len() == 1).then(|| sources.origin_of(p)).flatten()
        };
        let repo = pr
            .repo
            .or_else(|| self.tab_path(tab).and_then(lone_origin))?;
        Some(TabPr {
            number: pr.number,
            repo: Some(repo),
        })
    }

    /// Whether a PR the lookups know of has merged.
    fn pr_merged(&self, pr: &TabPr) -> bool {
        self.tab_pr_facts(pr)
            .is_some_and(|f| f.state == crate::facts::PrState::Merged)
    }

    /// Whether a dependency is done: its tab closed, or the PR it is bound
    /// to merged, as GitHub reports it (never the `@tab_landed` mark).
    fn tab_dep_done(&self, d: &Dep) -> bool {
        !self.tabs.contains_key(&d.tab) || d.pr.as_ref().is_some_and(|p| self.pr_merged(p))
    }

    /// Whether a tab would be done as soon as one waited on it: the PR a
    /// dependency would be bound to has merged.
    fn tab_done_now(&self, tab: TabId) -> bool {
        self.tab_pr_to_bind(tab).is_some_and(|p| self.pr_merged(&p))
    }

    /// What every open tab waits on, by ID, for finding a loop.
    fn tab_waits_all(&self) -> HashMap<TabId, Vec<TabId>> {
        self.tabs
            .keys()
            .map(|&t| (t, self.tab_waits(t).into_iter().map(|d| d.tab).collect()))
            .collect()
    }

    /// The picker of the tabs `tab` can wait on (board 207): every other
    /// open tab in the sidebar's order, by number and name with what it is
    /// doing, but those it waits on already and those already done.
    pub fn tab_waits_menu(&mut self, client: ClientId, tab: TabId) {
        if !settings::is_on(Key::TAB_WAITS_ON) {
            self.say(
                Some(client),
                "Letting a tab wait on another is off in Settings (tab_waits_on).",
            );
            return;
        }
        let all = self.sidebar_all_tabs();
        let r = Rules::now();
        let Some(this) = all.iter().find(|t| t.id == tab) else {
            return;
        };
        let index = this.index;
        let already: Vec<TabId> = self.tab_waits(tab).iter().map(|d| d.tab).collect();
        let mut offered: Vec<TabId> = Vec::new();
        let mut options: Vec<MenuOption> = Vec::new();
        let mut done: Vec<usize> = Vec::new();
        for t in model::sidebar_order(&all, None, &r) {
            if t.id == tab || already.contains(&t.id) {
                continue;
            }
            if self.tab_done_now(t.id) {
                done.push(t.index);
                continue;
            }
            let doing = [
                Some(t.state.name().to_string()),
                t.pr.map(|n| format!("PR {n}")),
            ]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ");
            options.push(MenuOption::new(format!("{} {}", t.index, t.name)).aside(doing));
            offered.push(t.id);
        }
        if options.is_empty() {
            self.say(
                Some(client),
                &format!("Tab {index} has no other open tab to wait on that isn't done."),
            );
            return;
        }
        done.sort_unstable();
        let mut about = String::from(
            "Each is done once the PR it follows now merges (its first, with none yet) or it closes; it goes on once all are done.",
        );
        if !done.is_empty() {
            let numbers: Vec<String> = done.iter().map(ToString::to_string).collect();
            let tabs = if done.len() == 1 { "tab" } else { "tabs" };
            about = format!(
                "Not offered: {tabs} {}, its PR merged. {about}",
                numbers.join(", ")
            );
        }
        let menu = Menu::new(format!("Tab {index} waits on…"), options).foot("", about);
        self.choose(client, menu, move |server, client, chose| {
            if let Some(on) = chose.and_then(|i| offered.get(i).copied()) {
                server.tab_wait_on(client, tab, on);
            }
        });
    }

    /// `tab` made to wait on `on`, checked again as it is confirmed, since
    /// either may have changed while the picker was open: both open, `on`
    /// not done, and no loop.
    pub(crate) fn tab_wait_on(&mut self, client: ClientId, tab: TabId, on: TabId) {
        if !settings::is_on(Key::TAB_WAITS_ON) {
            return;
        }
        let (n, m) = (self.tab_number(tab), self.tab_number(on));
        if !self.tabs.contains_key(&tab) || !self.tabs.contains_key(&on) {
            self.say(Some(client), "That tab has closed.");
            return;
        }
        if self.tab_done_now(on) {
            self.say(
                Some(client),
                &format!("Tab {n} can't wait on tab {m}: its PR has merged."),
            );
            return;
        }
        if waits::would_loop(&self.tab_waits_all(), tab, on) {
            self.say(
                Some(client),
                &format!("Tab {n} can't wait on tab {m}: tab {m} already waits on tab {n}."),
            );
            return;
        }
        let mut deps = self.tab_waits(tab);
        if deps.iter().any(|d| d.tab == on) {
            return;
        }
        deps.push(Dep {
            tab: on,
            pr: self.tab_pr_to_bind(on),
        });
        self.set_tab_waits(tab, &deps);
        self.tab_waits_moved(&[tab]);
    }

    /// "Stop waiting on tab N": the tab numbered `on` taken off what `tab`
    /// waits on.
    pub fn tab_stop_waiting(&mut self, _client: ClientId, tab: TabId, on: usize) {
        // A menu left open as the setting went off keeps what it waits on.
        if !settings::is_on(Key::TAB_WAITS_ON) {
            return;
        }
        let mut deps = self.tab_waits(tab);
        let before = deps.len();
        deps.retain(|d| self.tab_number(d.tab) != on || !self.tabs.contains_key(&d.tab));
        if deps.len() != before {
            self.set_tab_waits(tab, &deps);
            self.tab_waits_moved(&[tab]);
        }
    }

    /// The PRs dependencies are bound to that haven't merged, for the PR
    /// lookup to keep asking about, whether or not their tab still follows
    /// them; none with Settings' `tab_waits_on` off.
    pub(crate) fn tab_waits_bound(&self) -> Vec<PrKey> {
        if !settings::is_on(Key::TAB_WAITS_ON) {
            return Vec::new();
        }
        let mut keys: Vec<PrKey> = Vec::new();
        for &t in self.tabs.keys() {
            for d in self.tab_waits(t) {
                let Some(TabPr {
                    number,
                    repo: Some(repo),
                }) = d.pr
                else {
                    continue;
                };
                // GitHub's Int: one past it, written by hand, would fail the
                // whole batch the tabs' PRs are asked in.
                if number > i32::MAX as u64 {
                    continue;
                }
                let key = PrKey::Number { repo, number };
                if !keys.contains(&key) {
                    keys.push(key);
                }
            }
        }
        keys
    }

    /// Binds each dependency on a tab with no PR yet to the PR it follows
    /// now, and drops each one done, saying which tabs that lets go on: on
    /// each pass and each answer of the PR lookup, with Settings'
    /// `tab_waits_on` on. Turned on again, the ones done meanwhile are
    /// dropped together.
    pub(crate) fn tab_waits_settle(&mut self) {
        if !settings::is_on(Key::TAB_WAITS_ON) {
            return;
        }
        let waiting: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|(_, t)| t.opts.contains_key(waits::OPTION))
            .map(|(id, _)| *id)
            .collect();
        // Tabs let go on, under the tab whose merge did it.
        let mut freed: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut moved: Vec<TabId> = Vec::new();
        for tab in waiting {
            let deps = self.tab_waits(tab);
            let mut kept: Vec<Dep> = Vec::new();
            let mut done_by: Vec<usize> = Vec::new();
            for mut d in deps.iter().cloned() {
                if d.pr.is_none() && self.tabs.contains_key(&d.tab) {
                    d.pr = self.tab_pr_to_bind(d.tab);
                }
                if self.tab_dep_done(&d) {
                    done_by.push(self.tab_number(d.tab));
                } else {
                    kept.push(d);
                }
            }
            if kept == deps {
                continue;
            }
            self.set_tab_waits(tab, &kept);
            if kept.is_empty() {
                moved.push(tab);
                // The last one done: said under the tab whose merge did it,
                // unless the tab it waited on has gone with no number.
                if let Some(&by) = done_by.iter().rev().find(|n| **n > 0) {
                    let n = self.tab_number(tab);
                    match freed.iter_mut().find(|(b, _)| *b == by) {
                        Some((_, tabs)) => tabs.push(n),
                        None => freed.push((by, vec![n])),
                    }
                }
            } else if kept.len() < deps.len() {
                moved.push(tab);
            }
        }
        if !moved.is_empty() {
            self.tab_waits_moved(&moved);
        }
        let said: Vec<String> = freed
            .into_iter()
            .map(|(by, mut tabs)| {
                tabs.sort_unstable();
                waits::let_go_words(&tabs, by, "merged")
            })
            .collect();
        if !said.is_empty() {
            self.say(None, &said.join(" "));
        }
    }

    /// A tab closing, before it is taken out: out of the sidebar's select
    /// mode, and out of what the other tabs wait on.
    pub(crate) fn sidebar_tab_closing(&mut self, closed: TabId) {
        for side in self.part_mut::<Sidebar>().sides.values_mut() {
            if let Some(picked) = side.select.as_mut() {
                picked.remove(&closed);
            }
        }
        self.tab_waits_closed(closed);
    }

    /// A tab closing, before it is taken out: dropped from every tab that
    /// waits on it, with Settings' `tab_waits_on` off too, saying which
    /// tabs that lets go on while it is on, or, while the sidebar's select
    /// mode closes several, keeping it for its "Closed N tabs." message.
    fn tab_waits_closed(&mut self, closed: TabId) {
        let by = self.tab_number(closed);
        let waiting: Vec<TabId> = self
            .tabs
            .keys()
            .copied()
            .filter(|&t| t != closed && self.tab_waits(t).iter().any(|d| d.tab == closed))
            .collect();
        if waiting.is_empty() {
            return;
        }
        let on = settings::is_on(Key::TAB_WAITS_ON);
        let mut freed: Vec<TabId> = Vec::new();
        for &tab in &waiting {
            let mut deps = self.tab_waits(tab);
            deps.retain(|d| d.tab != closed);
            // Only those still to come count: one whose others are all
            // done goes on too. Off, the others wait to be checked once on.
            if on && deps.iter().all(|d| self.tab_dep_done(d)) {
                deps.clear();
            }
            if deps.is_empty() {
                freed.push(tab);
            }
            self.set_tab_waits(tab, &deps);
        }
        self.tab_waits_moved(&waiting);
        if !on || freed.is_empty() || by == 0 {
            return;
        }
        match self.part_mut::<Sidebar>().waits_held.as_mut() {
            Some(held) => held.push((by, freed)),
            None => {
                let said = self.let_go_said(by, &freed);
                self.say(None, &said);
            }
        }
    }

    /// What is said once the tab numbered `by` has closed, of the tabs it
    /// lets go on that are still open; empty with none.
    fn let_go_said(&self, by: usize, freed: &[TabId]) -> String {
        let mut numbers: Vec<usize> = freed
            .iter()
            .filter(|t| self.tabs.contains_key(t))
            .map(|&t| self.tab_number(t))
            .collect();
        if numbers.is_empty() {
            return String::new();
        }
        numbers.sort_unstable();
        waits::let_go_words(&numbers, by, "closed")
    }

    /// Several tabs closed together, those still open (the sidebar's
    /// select mode, a tab's Close, Close every Merged tab): how many, and
    /// what their closing lets go on, for the message that says so, each
    /// sentence after a space, since one message would replace another.
    pub(crate) fn kill_tabs_saying(&mut self, tabs: &[TabId]) -> (usize, String) {
        self.part_mut::<Sidebar>().waits_held = Some(Vec::new());
        let mut closed = 0;
        for &tab in tabs {
            if self.tabs.contains_key(&tab) {
                self.kill_tab(tab);
                closed += 1;
            }
        }
        // Only the tabs still open after the whole batch.
        let held = self
            .part_mut::<Sidebar>()
            .waits_held
            .take()
            .unwrap_or_default();
        let said: String = held
            .iter()
            .map(|(by, freed)| self.let_go_said(*by, freed))
            .filter(|s| !s.is_empty())
            .map(|s| format!(" {s}"))
            .collect();
        (closed, said)
    }

    /// Tabs that started or stopped waiting, or lost a dependency: their
    /// held place in a sidebar held still dropped, so each shows where it
    /// goes now, and every view drawn again.
    fn tab_waits_moved(&mut self, tabs: &[TabId]) {
        for side in self.part_mut::<Sidebar>().sides.values_mut() {
            if let Some(frozen) = side.frozen.as_mut() {
                for t in tabs {
                    frozen.remove(t);
                }
            }
        }
        for &t in tabs {
            self.redraw_tab(t);
        }
        self.dirty_sidebars();
        self.mission_redraw();
    }
}

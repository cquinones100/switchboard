//! Naming the tabs on the server: what tmux/window-names.sh did for every
//! window on every pane focus, done in the server task from `Names`, on a
//! focus, a tab switch and every tick. Each tab's label and color are kept
//! for the header, `switchboard list` and later parts (the sidebar, the
//! Slack relay) to read, as the window's `@tab_label` was, and the lookups a
//! directory needs run in background tasks that answer with
//! its part's event, so neither a focus nor a draw ever waits on the
//! network or starts a process.

use crate::mux::part::CtxExt;
use crate::settings::Key;
use std::path::{Path, PathBuf};
use std::time::Instant;

use crate::{paths, util};

use super::color::{self, Rgb};
use super::label::{self, PaneKind};
use super::names::{Answer, Ask};
use super::prs::{self, TabPr};
use super::{git, title};
use crate::integrations::github::Repo;
use crate::mission::MissionState;
use crate::mux::TabId;
use crate::mux::server::{ClientId, Event, Server};
use crate::sources::Sources;
use crate::tabs::TabNames;
use crate::ui::{Menu, MenuOption};

/// Where the PRs and titles found are kept for the next server, as
/// window-pr.sh and ticket-title.sh kept theirs under `~/.cache`.
fn names_file() -> PathBuf {
    paths::cache_dir().join("tab-names.json")
}

/// The tab option holding the name `Server::keep_worktree_name` gave the
/// tab, saved with the layout as `@tab_name` is.
pub const KEPT_NAME: &str = "@tab_name_kept";

/// The tab option naming the worktree the kept name came from, which
/// `Server::give_back_kept_name` watches the tab return to.
pub const KEPT_FROM: &str = "@tab_name_kept_from";

/// The tab option naming the pane whose arrival in the main clone kept the
/// name, which gives it back as it moves on elsewhere.
pub const KEPT_BY: &str = "@tab_name_kept_by";

/// The pane option holding its `WorktreeNote`, as JSON.
const WORKTREE_NOTE: &str = "@worktree_note";

/// The tab option naming the main clone the name was kept in.
pub const KEPT_IN: &str = "@tab_name_kept_in";

/// What a tab shows, as last worked out.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Shown {
    /// The directory it is named from (the window's `@tab_path`).
    pub path: Option<PathBuf>,
    /// Its label with no name of its own and no PR.
    pub label: String,
    pub pr: Option<u64>,
    /// The repository its PR is in, where the lookup found it (in a fork's
    /// clone, possibly the project upstream names); `None` when only its
    /// number is known, its directory's origin's then.
    pub pr_repo: Option<Repo>,
    /// Its PR's title, once its lookup has answered.
    pub pr_title: Option<String>,
    /// Whether that PR is yours and not a fork's (`names::Facts::pr_yours`).
    pub pr_yours: bool,
    /// Its label without a PR's title when only one can name it
    /// (`names::Facts::untitled`).
    pub untitled: Option<String>,
    /// The ticket its branch is for (`names::Facts::ticket`).
    pub ticket: Option<crate::tickets::Ticket>,
    /// The color it wears: its own or its project's, or gray with
    /// `tab_colors` `gray`.
    pub wears: Option<color::Wears>,
    /// The repository its directory is in, by its main clone's directory
    /// (`git::main_clone`), for the sidebar's repository filter.
    pub repo_dir: Option<PathBuf>,
    /// The linked worktree the directory it is named from is in, by its top
    /// directory; `None` in a main clone or outside git.
    pub worktree: Option<PathBuf>,
    /// The branch checked out there, as git's own files say it; `None` on
    /// no branch or outside git.
    pub branch: Option<String>,
    /// Whether that branch is its repository's default branch, as git's own
    /// files say it (`git::is_default_branch`).
    pub on_default: bool,
    /// Whether the directory it was named from was removed under its pane
    /// (a worktree cleaned up), its name kept from before.
    pub gone: bool,
}

impl Server {
    /// Works out what a tab shows from the directory of the pane it is named
    /// after, starting any lookup that directory needs, and redraws the
    /// session when it changed.
    pub fn name_tab(&mut self, tab_id: TabId) {
        // The PRs and titles the last server found, before anything is
        // asked for again.
        if !self.part::<TabNames>().restored {
            self.part_mut::<TabNames>().restored = true;
            if let Some(saved) = util::read_json(names_file()) {
                let names = &mut self.part_mut::<TabNames>().names;
                names.restore(&saved, Instant::now(), util::now_secs());
            }
        }
        let Some(tab) = self.tabs.get(&tab_id) else {
            return;
        };
        let panes = tab.layout.panes();
        let kinds: Vec<(PaneKind, bool)> = panes
            .iter()
            .map(|p| {
                let opts = self.panes.get(p).map(|s| &s.opts);
                let marked = |name: &str| {
                    opts.and_then(|o| o.get(name))
                        .is_some_and(|v| !v.is_empty() && v != "0")
                };
                let kind = if marked("@sidebar") {
                    PaneKind::Sidebar
                } else if marked("@notes_pane") {
                    PaneKind::Notes
                } else {
                    PaneKind::Work
                };
                (kind, *p == tab.active)
            })
            .collect();
        let naming = label::naming_pane(&kinds).map(|i| panes[i]);
        self.follow_worktree_panes(tab_id, &panes);
        let said = naming.and_then(|pane| self.pane_dir_as_said(pane));
        // A directory that can't be read (the pane's program just ended)
        // leaves the tab as it was, and so does one removed under the pane
        // once the tab was named from it (a worktree queue-and-clean cleaned
        // up, before the pane restarts in the main clone): the tab reads as
        // it did, its color and PR too, rather than as the ancestor left,
        // while its path (`@tab_path`, which the diff and others work in)
        // becomes that ancestor, a directory that exists. Arriving in the
        // main clone after that, it keeps the name (`follow_worktree_panes`).
        let Some(said) = said else {
            return;
        };
        let Some(dir) = util::nearest_existing(&said) else {
            return;
        };
        if dir != said
            && let Some(shown) = self.part_mut::<TabNames>().shown.get_mut(&tab_id)
        {
            shown.path = Some(dir);
            shown.gone = true;
            return;
        }
        self.keep_removed_worktree_name(tab_id, &dir);
        self.give_back_on_return(tab_id, &dir);
        let (facts, asks) = self
            .part_mut::<TabNames>()
            .names
            .facts(&dir, Instant::now());
        for ask in asks {
            self.start_lookup(ask);
        }
        let switches = self.part::<TabNames>().names.last_switches();
        let tint = switches
            .colors
            .apart
            .then(|| self.own_tint(tab_id, facts.tint))
            .flatten();
        let place = git::locate(&dir);
        let shown = Shown {
            label: facts.label,
            pr: facts.pr,
            pr_repo: facts.pr_repo,
            pr_title: facts.pr_title,
            pr_yours: facts.pr_yours,
            untitled: facts.untitled,
            ticket: facts.ticket,
            wears: Some(if switches.colors.colored {
                color::Wears::Tint {
                    tint: tint.unwrap_or(facts.tint),
                    shade: switches.colors.shade,
                }
            } else {
                color::Wears::Gray
            }),
            repo_dir: Some(
                place
                    .as_ref()
                    .map_or_else(|| dir.clone(), git::GitPlace::main_clone),
            ),
            branch: place
                .as_ref()
                .filter(|p| p.on_branch())
                .map(|p| p.branch.clone()),
            on_default: place
                .as_ref()
                .is_some_and(|p| p.on_branch() && git::is_default_branch(&p.common_dir, &p.branch)),
            worktree: place
                .filter(|p| p.worktree().is_some())
                .and_then(|_| git::top_level(&dir)),
            path: Some(dir),
            gone: false,
        };
        if self.part::<TabNames>().shown.get(&tab_id) != Some(&shown) {
            self.part_mut::<TabNames>().shown.insert(tab_id, shown);
            if self
                .tabs
                .get(&tab_id)
                .is_some_and(|t| t.opts.contains_key(super::beside::OPTION))
            {
                self.soon(move |server| server.beside_check(tab_id));
            }
            if let Some(name) = self.session_of_tab(tab_id).map(|s| s.name.clone()) {
                self.dirty_session(&name);
            }
        }
        let auto_name = self.tab_facts_label(tab_id);
        if let Some(tab) = self.tabs.get_mut(&tab_id) {
            tab.auto_name = auto_name;
        }
        if let Some(pane) = naming {
            self.note_worktree_name(tab_id, pane);
        }
    }

    /// Notes, for the pane a tab is named after while it is in a linked
    /// worktree and every other pane of the tab in that worktree, the name
    /// the tab would keep as that pane arrives in the worktree's main clone,
    /// so a pane that hasn't had the focus since brings the name the tab
    /// last showed there: its label without the `#<PR> ` in front, with
    /// its branch's PR's title only when that PR is yours and not a fork's
    /// (anyone else's title is their words, never a ticket), else its
    /// directory's name in its place.
    fn note_worktree_name(&mut self, tab_id: TabId, pane: crate::mux::PaneId) {
        let Some(shown) = self.part::<TabNames>().shown.get(&tab_id) else {
            return;
        };
        let (Some(worktree), Some(main)) = (shown.worktree.clone(), shown.repo_dir.clone()) else {
            return;
        };
        if shown.label.is_empty() {
            return;
        }
        let branch_pr_is_yours = shown.pr_yours
            && self
                .tab_current_pr(tab_id)
                .zip(self.tab_branch_pr(tab_id))
                .is_some_and(|(current, branch)| current.same(&branch));
        let name = if branch_pr_is_yours {
            self.tab_facts_label(tab_id)
        } else {
            self.tab_facts_without_pr_title(tab_id)
        };
        let panes = self
            .tabs
            .get(&tab_id)
            .map(|tab| tab.layout.panes())
            .unwrap_or_default();
        for p in panes {
            let had = self.worktree_note(p);
            let in_that_worktree = p == pane
                || self
                    .pane_dir_as_said(p)
                    .is_some_and(|dir| dir.starts_with(&worktree));
            if !in_that_worktree {
                // A note of an earlier worktree, the tab on other work now.
                if had.is_some_and(|n| n.worktree != worktree) {
                    self.set_worktree_note(p, None);
                }
                continue;
            }
            let note = super::WorktreeNote {
                worktree: worktree.clone(),
                main: main.clone(),
                name: name.clone(),
                arrived: false,
                spent: had
                    .as_ref()
                    .is_some_and(|n| n.worktree == worktree && n.spent),
            };
            if had.as_ref() != Some(&note) {
                self.set_worktree_note(p, Some(&note));
            }
        }
    }

    /// Follows every pane of the tab with a note from `note_worktree_name`,
    /// whichever has the focus: one arriving in its worktree's main clone
    /// from the worktree, whichever skill, command or `cd` took it there,
    /// the worktree removed or not, keeps the noted name as the tab's
    /// (`keep_worktree_name`), so a landed worktree's tab goes on saying
    /// what it did, rather than taking the main clone's name; one back in
    /// the worktree is ready to arrive again; one moved on anywhere else
    /// loses its note, and gives back a name its own arrival kept.
    fn follow_worktree_panes(&mut self, tab_id: TabId, panes: &[crate::mux::PaneId]) {
        self.follow_kept_by(tab_id);
        for &pane in panes {
            let Some(note) = self.worktree_note(pane) else {
                continue;
            };
            let Some(dir) = self.pane_dir_as_said(pane).filter(|d| d.is_dir()) else {
                continue;
            };
            if dir.starts_with(&note.worktree) {
                if note.arrived {
                    let back = super::WorktreeNote {
                        arrived: false,
                        ..note
                    };
                    self.set_worktree_note(pane, Some(&back));
                }
                continue;
            }
            let in_its_main_clone = git::locate(&dir)
                .is_some_and(|p| p.worktree().is_none() && p.main_clone() == note.main);
            if !in_its_main_clone {
                self.set_worktree_note(pane, None);
                continue;
            }
            if note.arrived {
                continue;
            }
            let arrived = super::WorktreeNote {
                arrived: true,
                ..note
            };
            self.set_worktree_note(pane, Some(&arrived));
            self.keep_worktree_name(tab_id, pane, &arrived);
        }
    }

    /// Gives back a kept name as the pane that kept it (`KEPT_BY`) moves on
    /// out of the main clone it was kept in, anywhere else, while the
    /// worktree it came from is still there.
    fn follow_kept_by(&mut self, tab_id: TabId) {
        let Some(tab) = self.tabs.get(&tab_id) else {
            return;
        };
        let (Some(by), Some(main)) = (tab.opts.get(KEPT_BY), tab.opts.get(KEPT_IN)) else {
            return;
        };
        // A landed worktree, gone, has no work to follow: its name stays.
        if tab
            .opts
            .get(KEPT_FROM)
            .is_none_or(|from| !Path::new(from).exists())
        {
            return;
        }
        let main = PathBuf::from(main);
        // A pane no longer in the tab (a layout restored under new ids) is
        // no move of the one that kept it.
        let Some(dir) = by
            .parse::<crate::mux::PaneId>()
            .ok()
            .filter(|pane| tab.layout.panes().contains(pane))
            .and_then(|pane| self.pane_dir_as_said(pane))
            .filter(|d| d.is_dir())
        else {
            return;
        };
        let still_in_that_main_clone =
            git::locate(&dir).is_some_and(|p| p.worktree().is_none() && p.main_clone() == main);
        if !still_in_that_main_clone {
            self.give_back_kept_name(tab_id);
        }
    }

    /// Keeps the name a pane of the tab noted for a worktree that is gone
    /// once the tab is named from that worktree's main clone (`dir`), by
    /// whichever pane: one left in the removed directory, never arriving
    /// anywhere itself, still gives the tab its name. A worktree a name was
    /// already kept from has had its say (`WorktreeNote::spent`), so a
    /// name kept and taken away by hand stays away.
    fn keep_removed_worktree_name(&mut self, tab_id: TabId, dir: &Path) {
        let Some(place) = git::locate(dir).filter(|p| p.worktree().is_none()) else {
            return;
        };
        let main = place.main_clone();
        let panes = self
            .tabs
            .get(&tab_id)
            .map(|tab| tab.layout.panes())
            .unwrap_or_default();
        let gone = panes.iter().find_map(|p| {
            let note = self.worktree_note(*p)?;
            (note.main == main && !note.spent && !note.worktree.exists()).then_some((*p, note))
        });
        // Kept for the pane that worked there, whichever pane names the tab.
        if let Some((noted_for, note)) = gone {
            self.keep_worktree_name(tab_id, noted_for, &note);
        }
    }

    /// Gives the tab, with no name of its own, the name `note` holds, as
    /// its `@tab_name`, so it is saved with the layout, and `/wt`, `wt`
    /// and a rename replace it as they do any other. It is also kept as
    /// `KEPT_NAME`, with the worktree as `KEPT_FROM`, the pane as `KEPT_BY`
    /// and the main clone as `KEPT_IN`, for `give_back_kept_name`. A note for a worktree that is
    /// gone is used once, so taking the name away by hand sticks.
    fn keep_worktree_name(
        &mut self,
        tab_id: TabId,
        pane: crate::mux::PaneId,
        note: &super::WorktreeNote,
    ) {
        if !note.worktree.exists() {
            self.set_worktree_note(pane, None);
        }
        if note.name.is_empty() || self.tab_own_name(tab_id).is_some() {
            return;
        }
        if let Some(tab) = self.tabs.get_mut(&tab_id) {
            tab.opts.insert("@tab_name".into(), note.name.clone());
            tab.opts.insert(KEPT_NAME.into(), note.name.clone());
            tab.opts.insert(
                KEPT_FROM.into(),
                note.worktree.to_string_lossy().into_owned(),
            );
            tab.opts.insert(KEPT_BY.into(), pane.to_string());
            tab.opts
                .insert(KEPT_IN.into(), note.main.to_string_lossy().into_owned());
        }
        // Kept once: a name taken away by hand stays away as the worktree
        // goes, whichever pane's note would keep it again.
        self.mark_spent(tab_id, &note.worktree, true);
    }

    /// Gives back a kept name as the tab is named from the worktree it came
    /// from, still there: a brief visit to the main clone, by any pane,
    /// leaves the tab following the work going on in the worktree.
    fn give_back_on_return(&mut self, tab_id: TabId, dir: &Path) {
        let back_where_it_was_kept = self
            .tabs
            .get(&tab_id)
            .and_then(|tab| tab.opts.get(KEPT_FROM))
            .is_some_and(|worktree| dir.starts_with(worktree));
        if !back_where_it_was_kept {
            return;
        }
        self.give_back_kept_name(tab_id);
    }

    /// Marks every note of the tab's panes for the worktree `dir` is in as
    /// `spent`, or not.
    fn mark_spent(&mut self, tab_id: TabId, dir: &Path, spent: bool) {
        let panes = self
            .tabs
            .get(&tab_id)
            .map(|tab| tab.layout.panes())
            .unwrap_or_default();
        for pane in panes {
            let Some(note) = self
                .worktree_note(pane)
                .filter(|n| dir.starts_with(&n.worktree) && n.spent != spent)
            else {
                continue;
            };
            let note = super::WorktreeNote { spent, ..note };
            self.set_worktree_note(pane, Some(&note));
        }
    }

    /// The note `note_worktree_name` keeps on a pane.
    fn worktree_note(&self, pane: crate::mux::PaneId) -> Option<super::WorktreeNote> {
        let text = self.panes.get(&pane)?.opts.get(WORKTREE_NOTE)?;
        serde_json::from_str(text).ok()
    }

    /// Keeps `note` on the pane, or takes its note off with `None`.
    fn set_worktree_note(&mut self, pane: crate::mux::PaneId, note: Option<&super::WorktreeNote>) {
        let Some(slot) = self.panes.get_mut(&pane) else {
            return;
        };
        match note.and_then(|n| serde_json::to_string(n).ok()) {
            Some(text) => {
                slot.opts.insert(WORKTREE_NOTE.into(), text);
            }
            None => {
                slot.opts.remove(WORKTREE_NOTE);
            }
        }
    }

    /// Takes back the name `keep_worktree_name` gave the tab, while it is
    /// still the one kept: a name given since (a rename) stays. Given back,
    /// not taken away by hand, so the worktree's notes count again once it
    /// goes, unless the name was taken away by hand already.
    fn give_back_kept_name(&mut self, tab_id: TabId) {
        let still_kept = self.tabs.get(&tab_id).and_then(|tab| {
            let kept = tab.opts.get(KEPT_NAME)?;
            (tab.opts.get("@tab_name") == Some(kept)).then(|| tab.opts.get(KEPT_FROM))?
        });
        if let Some(from) = still_kept.map(PathBuf::from) {
            self.mark_spent(tab_id, &from, false);
        }
        let Some(tab) = self.tabs.get_mut(&tab_id) else {
            return;
        };
        tab.opts.remove(KEPT_FROM);
        tab.opts.remove(KEPT_BY);
        tab.opts.remove(KEPT_IN);
        let kept = tab.opts.remove(KEPT_NAME);
        if kept.is_some() && tab.opts.get("@tab_name") == kept.as_ref() {
            tab.opts.remove("@tab_name");
        }
    }

    /// The tab's own tint (`@tab_hue`, `@tab_step`), given as it is first
    /// named: the one farthest from every other open tab's, in every
    /// session, starting from its directory's (`home`), kept in its options
    /// so it is saved with the layout and never changes while it is open.
    fn own_tint(&mut self, tab_id: TabId, home: color::Tint) -> Option<color::Tint> {
        if let Some(tint) = color::Tint::of_opts(&self.tabs.get(&tab_id)?.opts) {
            return Some(tint);
        }
        let taken: Vec<color::Tint> = self
            .tabs
            .iter()
            .filter(|(id, _)| **id != tab_id)
            .filter_map(|(_, tab)| color::Tint::of_opts(&tab.opts))
            .collect();
        let tint = color::apart(&taken, home);
        let opts = &mut self.tabs.get_mut(&tab_id)?.opts;
        opts.insert(color::HUE.into(), tint.hue.to_string());
        opts.insert(color::STEP.into(), tint.step.name().into());
        Some(tint)
    }

    /// Names every tab again, and forgets what was kept for tabs and
    /// directories that are gone.
    pub fn name_all_tabs(&mut self) {
        let ids: Vec<TabId> = self.tabs.keys().copied().collect();
        for id in ids {
            self.name_tab(id);
        }
        let tabs = &self.tabs;
        self.parts
            .get_mut::<TabNames>()
            .shown
            .retain(|id, _| tabs.contains_key(id));
        self.part_mut::<TabNames>().names.prune(Instant::now());
    }

    /// A lookup's answer, from its part's event: the tabs are named again
    /// when it changed what they show.
    pub fn tab_lookup(&mut self, answer: Answer) {
        let now = Instant::now();
        if self.part_mut::<TabNames>().names.answer(answer, now) {
            let saved = self.part::<TabNames>().names.saved(now, util::now_secs());
            let _ = util::write_atomic(names_file(), saved.to_string());
            self.name_all_tabs();
        }
    }

    // Runs a lookup off the server task, answering with its part's event.
    // A branch's PR isn't asked for while GitHub's lookups are slowed down
    // for its hour's limit (`sources::schedule::Budget`): the PR board's
    // answer still names it, and the lookup, unanswered, is asked again
    // once it counts as lost.
    fn start_lookup(&self, ask: Ask) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let left = crate::integrations::github::tightest_limit().map(|l| l.left());
        if matches!(ask, Ask::Pr { .. })
            && crate::sources::schedule::Budget::of(left)
                != crate::sources::schedule::Budget::Plenty
        {
            return;
        }
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let answer = ask.run().await;
            let _ = tx.send(Event::to::<TabNames>(answer));
        });
    }

    /// The tab's own name: its `@tab_name` option (what M-p's "Rename the
    /// tab", `/shape` and `/wt` for a note's item set, and `/wt` for a ticket clears), first, as
    /// tab-label.sh read it, else the one given with `rename-tab`.
    pub fn tab_own_name(&self, tab: TabId) -> Option<&str> {
        let tab = self.tabs.get(&tab)?;
        tab.opts
            .get("@tab_name")
            .map(String::as_str)
            .filter(|n| !n.is_empty())
            .or_else(|| (!tab.name.is_empty()).then_some(tab.name.as_str()))
    }

    /// The tab's label (what tmux kept in `@tab_label`): its own name, else
    /// its ticket and title, else its directory's name, with `#<PR> ` in
    /// front when its branch has one. Stored as it is: nothing here reads a
    /// `#` as a format, so none is doubled.
    pub fn tab_label(&self, tab: TabId) -> String {
        let facts = self.tab_facts_label(tab);
        label::label(self.tab_own_name(tab), &facts, self.tab_pr(tab))
    }

    /// `tab_label` with its directory's name in place of a PR's title
    /// (`@tab_label_without_pr_title`), for what reads the label for a
    /// ticket's ID, pins it as the tab's name or hands it to Claude: a PR's
    /// title is anyone's words (`Fix UTF-8 paths`), never a ticket.
    pub fn tab_label_without_pr_title(&self, tab: TabId) -> String {
        let facts = self.tab_facts_without_pr_title(tab);
        label::label(self.tab_own_name(tab), &facts, self.tab_pr(tab))
    }

    /// `tab_facts_label` with its directory's name in place of a PR's title.
    fn tab_facts_without_pr_title(&self, tab: TabId) -> String {
        self.part::<TabNames>()
            .shown
            .get(&tab)
            .map(|s| s.untitled.clone().unwrap_or_else(|| s.label.clone()))
            .or_else(|| self.tabs.get(&tab).map(|t| t.auto_name.clone()))
            .unwrap_or_default()
    }

    /// The tab's label with no name of its own and no PR number: its
    /// ticket and title, else its current PR's title, else its directory's
    /// name.
    fn tab_facts_label(&self, tab: TabId) -> String {
        let shown = self.part::<TabNames>().shown.get(&tab);
        let by_pr = shown.and_then(|s| s.untitled.as_deref()).map(|untitled| {
            match self.tab_pr_title(tab) {
                Some(title) => label::pr_label(untitled, &title),
                None => untitled.to_string(),
            }
        });
        by_pr
            .or_else(|| shown.map(|s| s.label.clone()))
            .or_else(|| self.tabs.get(&tab).map(|t| t.auto_name.clone()))
            .unwrap_or_default()
    }

    /// The color the tab wears: its own or its project's, or gray with
    /// `tab_colors` `gray`; `None` before its directory is known.
    pub fn tab_color(&self, tab: TabId) -> Option<Rgb> {
        self.tab_wears(tab).map(color::Wears::rgb)
    }

    /// That color as its hue, step and shade, for a frontend that draws it
    /// itself.
    pub fn tab_wears(&self, tab: TabId) -> Option<color::Wears> {
        self.part::<TabNames>().shown.get(&tab)?.wears
    }

    /// The directory the tab's name was worked out from (`@tab_path`).
    pub fn tab_path(&self, tab: TabId) -> Option<&Path> {
        self.part::<TabNames>().shown.get(&tab)?.path.as_deref()
    }

    /// The tab's current PR's number (`tabs::prs`): the one picked, else
    /// its branch's, else the newest its session opened.
    pub fn tab_pr(&self, tab: TabId) -> Option<u64> {
        self.tab_current_pr(tab).map(|p| p.number)
    }

    /// What `show @tab_pr` prints when it wasn't set by hand: the tab's
    /// current PR, `<owner>/<name>#<n>` (`#<n>` while its repository isn't
    /// known), which /approve-pr reads.
    pub fn tab_pr_option(&self, tab: TabId, name: &str) -> Option<String> {
        (name == "@tab_pr")
            .then(|| self.tab_current_pr(tab))
            .flatten()
            .map(|pr| pr.key())
    }

    /// The title of the tab's current PR, once known: its branch's as the
    /// tab names last found it, another's as the PR lookups hold it.
    pub fn tab_pr_title(&self, tab: TabId) -> Option<String> {
        let current = self.tab_current_pr(tab)?;
        if self.tab_branch_pr(tab).is_some_and(|b| b.same(&current)) {
            return self.part::<TabNames>().shown.get(&tab)?.pr_title.clone();
        }
        self.tab_pr_facts(&current)
            .map(|f| f.title.clone())
            .filter(|t| !t.trim().is_empty())
    }

    /// The PR of the tab's branch, as the tab names last found it.
    fn tab_branch_pr(&self, tab: TabId) -> Option<TabPr> {
        let shown = self.part::<TabNames>().shown.get(&tab)?;
        Some(TabPr {
            number: shown.pr?,
            repo: shown.pr_repo.clone(),
        })
    }

    /// Every PR the tab follows, in the order opened (`tabs::prs::joined`):
    /// its branch's alone with Settings' `github` off.
    pub fn tab_prs(&self, tab: TabId) -> Vec<TabPr> {
        let branch = self.tab_branch_pr(tab);
        let opened = self
            .tabs
            .get(&tab)
            .and_then(|t| t.opts.get(prs::LIST))
            .filter(|_| crate::settings::is_on(Key::GITHUB))
            .map(|v| prs::read(v))
            .unwrap_or_default();
        prs::joined(branch.as_ref(), &opened)
    }

    /// The tab's current PR among `tab_prs`.
    pub fn tab_current_pr(&self, tab: TabId) -> Option<TabPr> {
        let all = self.tab_prs(tab);
        let picked = self
            .tabs
            .get(&tab)
            .and_then(|t| t.opts.get(prs::CURRENT))
            .and_then(|v| TabPr::parse(v));
        let made = self
            .tabs
            .get(&tab)
            .map(|t| prs::read(t.opts.get(prs::MADE).map_or("", String::as_str)))
            .unwrap_or_default();
        let landed = self.landed_tab_prs(tab, &all);
        // A merged one of the session's only while it is the one kept, so
        // the label never leads with one about to leave the list; a closed
        // or unknown one only when the session made it, as before.
        let eligible = |pr: &TabPr| match self.tab_pr_facts(pr).map(|f| f.state) {
            Some(crate::facts::PrState::Open) => true,
            Some(crate::facts::PrState::Merged) => landed.iter().any(|l| l.same(pr)),
            _ => made.iter().any(|m| m.same(pr)),
        };
        prs::current(
            &all,
            self.tab_branch_pr(tab).as_ref(),
            picked.as_ref(),
            eligible,
        )
    }

    /// Whether `pr`, among the tab's PRs `all`, is a merged one its session
    /// made or worked on that the lookups keep on its list where the tab is now
    /// (`prs::merged_stays_current`), current as long as it stays there.
    fn landed_pr_stays(&self, tab: TabId, pr: &TabPr, all: &[TabPr]) -> bool {
        let Some(t) = self.tabs.get(&tab) else {
            return false;
        };
        let made = prs::read(t.opts.get(prs::MADE).map_or("", String::as_str));
        let Some(facts) = self
            .tab_pr_facts(pr)
            .filter(|f| f.state == crate::facts::PrState::Merged)
        else {
            return false;
        };
        if !prs::own(|k| t.opts.get(k).cloned())
            .iter()
            .any(|m| m.same(pr))
        {
            return false;
        }
        let shown = self.part::<TabNames>().shown.get(&tab);
        let same_repo = self.tab_in_pr_repo(tab, pr);
        let another_open = all.iter().any(|p| {
            !p.same(pr)
                && made.iter().any(|m| m.same(p))
                && self
                    .tab_pr_facts(p)
                    .is_some_and(|f| f.state == crate::facts::PrState::Open)
        });
        prs::merged_stays_current(
            &facts.head,
            &prs::Place {
                branch: shown.and_then(|s| s.branch.as_deref()),
                on_default: shown.is_some_and(|s| s.on_default),
                same_repo,
                another_open,
            },
        )
    }

    /// The tab's current PR when it isn't its branch's and its repository is
    /// known, which M-v opens by its number; `None` when the branch's PR is
    /// current, as before.
    pub fn tab_current_pr_elsewhere(&self, tab: TabId) -> Option<TabPr> {
        let current = self.tab_current_pr(tab)?;
        let branch = self.tab_branch_pr(tab);
        (current.repo.is_some() && branch.is_none_or(|b| !b.same(&current))).then_some(current)
    }

    /// `tab_current_pr_elsewhere` when you picked it, which M-d opens where
    /// its branch is checked out; a PR current only by being newest leaves
    /// M-d on the tab's own work.
    pub fn tab_picked_pr_elsewhere(&self, tab: TabId) -> Option<TabPr> {
        let picked = self
            .tabs
            .get(&tab)
            .and_then(|t| t.opts.get(prs::CURRENT))
            .and_then(|v| TabPr::parse(v))?;
        self.tab_current_pr_elsewhere(tab)
            .filter(|c| c.same(&picked))
    }

    /// Where a PR's branch is checked out, for M-d on a tab's current PR
    /// from another branch: an open tab's directory, else a worktree mission
    /// control has listed, on the PR's head branch in a clone of its
    /// repository (origin's or upstream's); else why not, in words. Reads
    /// git's files, so only on a key, never on the drawing path.
    pub fn checkout_of_pr(&self, pr: &TabPr) -> Result<PathBuf, String> {
        let head = self
            .tab_pr_facts(pr)
            .map(|f| f.head.clone())
            .filter(|h| !h.is_empty())
            .ok_or_else(|| format!("#{}'s branch isn't known yet: M-v shows the PR", pr.number))?;
        let repo = pr
            .repo
            .as_ref()
            .ok_or_else(|| format!("#{}'s repository isn't known", pr.number))?;
        let same = |r: &Option<crate::integrations::github::Repo>| {
            r.as_ref().is_some_and(|r| {
                r.owner.eq_ignore_ascii_case(&repo.owner) && r.name.eq_ignore_ascii_case(&repo.name)
            })
        };
        let tabs = self
            .sessions
            .iter()
            .flat_map(|s| s.tabs.clone())
            .filter_map(|t| self.tab_path(t).map(Path::to_path_buf));
        let trees = self
            .part::<MissionState>()
            .worktrees
            .values()
            .flatten()
            .map(|w| w.path.clone());
        tabs.chain(trees)
            .find(|dir| {
                git::locate(dir).is_some_and(|p| p.branch == head) && {
                    let remotes = crate::sources::repo::remotes_of(dir);
                    same(&remotes.origin) || same(&remotes.upstream)
                }
            })
            .ok_or_else(|| {
                format!(
                    "#{}'s branch, {head}, isn't checked out here: M-v shows the PR",
                    pr.number
                )
            })
    }

    /// With several PRs, the current one's place in the order opened (from
    /// 1), how many, and its number, as the tab's header says them.
    pub fn tab_pr_place(&self, tab: TabId) -> Option<(usize, usize, u64)> {
        let all = self.tab_prs(tab);
        if all.len() < 2 {
            return None;
        }
        let current = self.tab_current_pr(tab)?;
        let at = all.iter().position(|p| p.same(&current))?;
        Some((at + 1, all.len(), current.number))
    }

    /// Adds the PRs a tab's session opened to the ones it follows
    /// (`@tab_prs`), with Settings' `github` on.
    pub fn follow_tab_prs(&mut self, tab: TabId, opened: Vec<crate::agent::prs::Opened>) {
        if opened.is_empty() || !crate::settings::is_on(Key::GITHUB) {
            return;
        }
        let Some(t) = self.tabs.get_mut(&tab) else {
            return;
        };
        let mut list = prs::read(t.opts.get(prs::LIST).map_or("", String::as_str));
        let mut made = prs::read(t.opts.get(prs::MADE).map_or("", String::as_str));
        let mut changed = false;
        for opened in opened {
            let pr = TabPr {
                number: opened.number,
                repo: Some(opened.repo),
            };
            if opened.made
                && let Some(more) = prs::with(&made, pr.clone())
            {
                made = more;
                changed = true;
                // A PR made since is newer work than the one last worked on.
                t.opts.remove(prs::LAST_HEAD);
            }
            if let Some(more) = prs::with(&list, pr) {
                list = more;
                changed = true;
            }
        }
        if changed {
            t.opts.insert(prs::LIST.into(), prs::write(&list));
            t.opts.insert(prs::MADE.into(), prs::write(&made));
            self.dirty_tab_everywhere(tab);
            self.beside_check(tab);
        }
    }

    /// "Show another of this tab's PRs" (board 129): a picker of the PRs the
    /// tab follows, in the order opened, the current one chosen as it
    /// opens, each with its repository, title and where it stands; the one
    /// picked becomes current.
    pub fn pick_from_tab_prs(&mut self, client: ClientId, tab: TabId) {
        let all = self.tab_prs(tab);
        if all.len() < 2 {
            let said = match all.first() {
                Some(pr) => format!("This tab follows one PR, #{}", pr.number),
                None => "This tab follows no PR".to_string(),
            };
            self.say(Some(client), &said);
            return;
        }
        let current = self.tab_current_pr(tab);
        let mut items = Vec::new();
        let mut start = 0;
        for (i, pr) in all.iter().enumerate() {
            let facts = self.tab_pr_facts(pr);
            let repo = pr.repo.as_ref().map(|r| r.name.clone()).unwrap_or_default();
            let title = facts.map(|f| f.title.as_str()).unwrap_or("");
            let is_current = current.as_ref().is_some_and(|c| c.same(pr));
            if is_current {
                start = i;
            }
            items.push(crate::ui::PickItem {
                text: format!("#{}  {repo}  {title}", pr.number),
                tags: facts.map(prs::standing_long).unwrap_or_default(),
                key: if is_current {
                    "current".into()
                } else {
                    String::new()
                },
                value: pr.key(),
                ..Default::default()
            });
        }
        let count = items.len();
        let picker = crate::ui::Picker::new("Show another of this tab's PRs", items)
            .named("tab-prs")
            .prompt(format!("{count} PRs> "))
            .keep_order()
            .start_on(start);
        self.pick(client, picker, move |server, client, picked| {
            let Some(picked) = picked else {
                return;
            };
            let chosen = server
                .tab_prs(tab)
                .into_iter()
                .find(|p| p.key() == picked.value);
            if let Some(pr) = chosen {
                server.pick_tab_pr(tab, &pr);
                server.reopen_on_current_pr(client, tab);
            }
        });
    }

    /// The PR view or the diff open in the tab in front of `client`, opened
    /// again on the tab's current PR once another is picked, so a pick from
    /// their own menus shows the PR picked.
    fn reopen_on_current_pr(&mut self, client: ClientId, tab: TabId) {
        let in_front = self
            .clients
            .get(&client)
            .and_then(|c| self.session(&c.session))
            .is_some_and(|s| s.current == tab);
        if !in_front {
            return;
        }
        let is_the_apps = self.app_view_on_current_pr(client, tab);
        if !is_the_apps
            && let Some(view) =
                self.part::<crate::views::Views>()
                    .marked_in(self, tab, crate::views::PR_VIEW)
        {
            self.kill_pane(view);
            self.with(|p: &mut crate::views::Views, ctx| {
                p.command(ctx, client, crate::views::commands::PR_VIEW)
            });
        }
        // One under the client's own view stays there, as one parked would.
        let diff = self.part::<crate::diff::serve::Diff>().here(self, client);
        if let Some(diff) = diff.filter(|d| !self.is_hidden(client, *d)) {
            self.kill_pane(diff);
            self.with(|p: &mut crate::diff::serve::Diff, ctx| {
                p.command(ctx, client, crate::diff::commands::DIFF)
            });
        }
    }

    /// Makes `pr` the tab's current PR, for M-v, M-d and its label.
    pub fn pick_tab_pr(&mut self, tab: TabId, pr: &TabPr) {
        if let Some(t) = self.tabs.get_mut(&tab) {
            t.opts.insert(prs::CURRENT.into(), pr.key());
            self.dirty_tab_everywhere(tab);
        }
    }

    /// Keeps `on_head`, PRs on a tab's list the tab is seen on the head
    /// branch of, as ones its session worked on (`prs::WORKED`, but those it
    /// made), so one it only looked at with `gh pr view`, then worked on and
    /// landed, stays current back on the default branch as one it made does;
    /// and the last of them as the one last worked on (`prs::LAST_HEAD`).
    fn count_as_worked_on(&mut self, tab: TabId, on_head: Vec<TabPr>) {
        let Some(t) = self.tabs.get_mut(&tab) else {
            return;
        };
        let Some(last) = on_head.last() else {
            t.opts.remove(prs::ON_HEAD);
            return;
        };
        // Only as the tab comes onto the branch, so a PR made since while it
        // stays there is still the newer work.
        if t.opts.get(prs::ON_HEAD) != Some(&last.key()) {
            t.opts.insert(prs::ON_HEAD.into(), last.key());
            t.opts.insert(prs::LAST_HEAD.into(), last.key());
        }
        let made = prs::read(t.opts.get(prs::MADE).map_or("", String::as_str));
        let mut worked = prs::read(t.opts.get(prs::WORKED).map_or("", String::as_str));
        let mut changed = false;
        for pr in on_head
            .into_iter()
            .filter(|p| !made.iter().any(|m| m.same(p)))
        {
            if let Some(more) = prs::with(&worked, pr) {
                worked = more;
                changed = true;
            }
        }
        if changed {
            t.opts.insert(prs::WORKED.into(), prs::write(&worked));
        }
    }

    /// The merged PRs of the session's, among the tab's PRs `all`, that the
    /// lookups keep on its list where the tab is now: each on its own branch,
    /// and on the default branch one alone (the one last worked on, else the
    /// newest the session made, else the newest it worked on), which is the
    /// one current there.
    fn landed_tab_prs(&self, tab: TabId, all: &[TabPr]) -> Vec<TabPr> {
        let Some(t) = self.tabs.get(&tab) else {
            return Vec::new();
        };
        let branch = self
            .part::<TabNames>()
            .shown
            .get(&tab)
            .and_then(|s| s.branch.as_deref());
        let on_head = |p: &TabPr| self.on_pr_head(branch, p);
        let staying: Vec<&TabPr> = all
            .iter()
            .filter(|p| self.landed_pr_stays(tab, p, all))
            .collect();
        let made = prs::read(t.opts.get(prs::MADE).map_or("", String::as_str));
        let last = t.opts.get(prs::LAST_HEAD).and_then(|v| TabPr::parse(v));
        let elsewhere = || staying.iter().rev().filter(|p| !on_head(p));
        let one = elsewhere()
            .find(|p| last.as_ref().is_some_and(|l| l.same(p)))
            .or_else(|| elsewhere().find(|p| made.iter().any(|m| m.same(p))))
            .or_else(|| elsewhere().next())
            .copied();
        staying
            .into_iter()
            .filter(|p| on_head(p) || one.is_some_and(|n| n.same(p)))
            .cloned()
            .collect()
    }

    /// Whether the tab's directory is in `pr`'s repository: origin's, or in
    /// a fork's clone upstream's too, where its PRs open. Unknown, and so
    /// taken as yes, only until the lookups have read the directory's
    /// remotes; read with no GitHub repository among them, it is another's.
    fn tab_in_pr_repo(&self, tab: TabId, pr: &TabPr) -> bool {
        self.tab_pr_repo_known(tab, pr).unwrap_or(true)
    }

    /// `tab_in_pr_repo`, `None` while either repository isn't known.
    fn tab_pr_repo_known(&self, tab: TabId, pr: &TabPr) -> Option<bool> {
        let repos = self
            .tab_path(tab)
            .and_then(|p| self.part::<Sources>().repos_kept(p));
        let repo = pr.repo.as_ref()?.to_string();
        Some(repos?.iter().any(|r| r.eq_ignore_ascii_case(&repo)))
    }

    /// Whether `branch`, a tab's, is `pr`'s head, as the lookups know it.
    fn on_pr_head(&self, branch: Option<&str>, pr: &TabPr) -> bool {
        self.tab_pr_facts(pr)
            .is_some_and(|f| !f.head.is_empty() && branch == Some(f.head.as_str()))
    }

    /// Counts each listed PR the tab is on the head branch of as one its
    /// session worked on (`count_as_worked_on`), then takes the merged and
    /// closed PRs (`done`) a tab's session opened off
    /// its list once they have been seen so: a lookup's answer while the
    /// tab is in front of someone marks each, and the next answer takes the
    /// marked ones off. The branch's PR, never stored, shows as it always
    /// has, and a merged one the session made or worked on stays while
    /// `prs::merged_stays_current` holds for it (on the default branch, one
    /// alone, `landed_tab_prs`), so a tab whose PR landed
    /// keeps it once the landing has moved it back to the main clone.
    pub fn drop_finished_tab_prs(&mut self, done: impl Fn(&TabPr) -> bool) {
        let ids: Vec<TabId> = self
            .tabs
            .iter()
            .filter(|(_, t)| t.opts.get(prs::LIST).is_some_and(|v| !v.is_empty()))
            .map(|(id, _)| *id)
            .collect();
        let mut seen = std::mem::take(&mut self.part_mut::<TabNames>().finished_seen);
        seen.retain(|(id, _)| ids.contains(id));
        for id in ids {
            let in_front = self.tab_in_front(id);
            let branch = self
                .part::<TabNames>()
                .shown
                .get(&id)
                .and_then(|s| s.branch.clone());
            // Never from the default branch, which a fork's PR may share
            // the name of while the tab only looks at it.
            let on_default = self
                .part::<TabNames>()
                .shown
                .get(&id)
                .is_some_and(|s| s.on_default);
            let on_head: Vec<TabPr> = if on_default {
                Vec::new()
            } else {
                let t = self.tabs.get(&id).expect("listed above");
                prs::read(t.opts.get(prs::LIST).map_or("", String::as_str))
                    .into_iter()
                    .filter(|p| {
                        self.on_pr_head(branch.as_deref(), p)
                            && self.tab_pr_repo_known(id, p) == Some(true)
                    })
                    .collect()
            };
            self.count_as_worked_on(id, on_head);
            let all = self.tab_prs(id);
            let landed = self.landed_tab_prs(id, &all);
            let t = self.tabs.get_mut(&id).expect("listed above");
            let list = prs::read(t.opts.get(prs::LIST).map_or("", String::as_str));
            let done = |p: &TabPr| done(p) && !landed.iter().any(|l| l.same(p));
            let mut left = Vec::new();
            for pr in list.iter().filter(|p| done(p)) {
                let key = (id, pr.key());
                if !seen.contains(&key) {
                    if in_front {
                        seen.insert(key);
                    }
                    left.push(pr.clone());
                }
            }
            let left: Vec<TabPr> = list
                .iter()
                .filter(|p| !done(p) || left.contains(p))
                .cloned()
                .collect();
            if left.len() != list.len() {
                seen.retain(|(tab, key)| *tab != id || left.iter().any(|p| p.key() == *key));
                for key in [prs::MADE, prs::WORKED] {
                    let kept: Vec<TabPr> = prs::read(t.opts.get(key).map_or("", String::as_str))
                        .into_iter()
                        .filter(|m| left.iter().any(|p| p.same(m)))
                        .collect();
                    if t.opts.contains_key(key) {
                        t.opts.insert(key.into(), prs::write(&kept));
                    }
                }
                // A pick that left the list goes with it, so the PR viewed
                // again later isn't current by an old pick.
                for key in [prs::CURRENT, prs::LAST_HEAD] {
                    let pr = t.opts.get(key).and_then(|v| TabPr::parse(v));
                    if pr.is_some_and(|p| !left.iter().any(|l| l.same(&p))) {
                        t.opts.remove(key);
                    }
                }
                t.opts.insert(prs::LIST.into(), prs::write(&left));
                self.dirty_tab_everywhere(id);
            }
        }
        self.part_mut::<TabNames>().finished_seen = seen;
    }

    /// Redraws whatever shows a tab: its session's header, the sidebars and
    /// mission control.
    fn dirty_tab_everywhere(&mut self, tab: TabId) {
        if let Some(name) = self.session_of_tab(tab).map(|s| s.name.clone()) {
            self.dirty_session(&name);
        }
        self.redraw_everywhere();
    }

    /// The ticket the tab's branch is for, its GitHub issue or Linear
    /// ticket, as its directory's facts last said (`tabs::names`).
    pub fn tab_ticket(&self, tab: TabId) -> Option<&crate::tickets::Ticket> {
        self.part::<TabNames>().shown.get(&tab)?.ticket.as_ref()
    }

    /// The repository the tab's PR is in, when its lookup said: origin's,
    /// or in a fork's clone the project upstream names.
    pub fn tab_pr_repo(&self, tab: TabId) -> Option<Repo> {
        self.tab_current_pr(tab)?.repo
    }

    /// A tab's full title where its name is a note item cut short: its
    /// `@tab_title`, else, for a tab opened before there was one, the
    /// autopilot's `@autopilot_item`, either only while the tab's
    /// name is still that item cut short (src/tabs/title.rs), or a GitHub
    /// issue's reference it starts with (`<owner>/<repo>#<n>: <title>`), as
    /// an earlier build named an issue's tab.
    pub fn tab_full_title(&self, tab: TabId) -> Option<String> {
        let opts = &self.tabs.get(&tab)?.opts;
        let name = opts.get("@tab_name").map(String::as_str).unwrap_or("");
        let issue = |whole: &str| !name.is_empty() && whole.starts_with(&format!("{name}: "));
        ["@tab_title", "@autopilot_item"]
            .iter()
            .filter_map(|k| opts.get(*k))
            .find(|whole| title::cut_of(name, whole) || issue(whole))
            .cloned()
    }

    /// The full title's box for a tab (src/tabs/title.rs): its whole title, and its
    /// branch, directory, PR and ticket, with Copy the title and Close.
    pub fn show_tab_title(&mut self, client: ClientId, tab: TabId) {
        if self.session_of_tab(tab).is_none() {
            return;
        }
        let number = self.tab_number(tab);
        let label = self.tab_label(tab);
        let path = self.tab_path(tab).map(Path::to_path_buf);
        let place = path.as_deref().and_then(git::locate);
        let branch = place.as_ref().map(|p| p.branch.clone());
        // A note item's whole first line, where the tab bar has it cut
        // short, else the item its branch is for, read from git's config.
        let whole = self.tab_full_title(tab).or_else(|| {
            let place = place.as_ref().filter(|p| p.on_branch())?;
            let config = std::fs::read_to_string(place.common_dir.join("config")).ok()?;
            let item = title::wt_item(&config, &place.branch)?;
            let own = self.tab_own_name(tab).unwrap_or("");
            title::cut_of(own, &item).then_some(item)
        });
        let full = match (whole, self.tab_pr(tab)) {
            (Some(whole), Some(n)) => format!("#{n} {whole}"),
            (Some(whole), None) => whole,
            (None, _) => label,
        };
        let pr_title = self.tab_pr_title(tab);
        let ticket = self.tab_ticket(tab).map(crate::tickets::Ticket::short);
        let facts = title::facts(
            branch.as_deref(),
            path.as_deref().map(paths::tilde).as_deref(),
            self.tab_pr(tab).map(|n| (n, pr_title.as_deref())),
            ticket.as_deref(),
        );
        let menu = Menu::new(
            format!("Tab {number}"),
            vec![
                MenuOption::new("Copy the title").key('y'),
                MenuOption::new("Close"),
            ],
        )
        .body(title::body(&full, &facts));
        self.about_tab(client, tab, move |s| {
            s.choose(client, menu, move |server, client, chose| {
                if chose == Some(0) {
                    server.to_clipboard(Some(client), &full);
                    server.say(Some(client), "Copied the tab's title");
                }
            })
        });
    }
}

crate::mux::part::core_part!(
    TabNames, "the tabs' names", crate::tabs::Answer => tab_lookup; tick: name_all_tabs
);

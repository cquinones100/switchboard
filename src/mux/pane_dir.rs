//! The directory a pane is in, and the one a view key reads for its tab
//! (M-v, M-i, M-m), each found in two steps: what the server holds is
//! gathered on its task (`Server::pane_place`, `Server::view_dir`), and
//! what is read of the processes and the disk is read by `there` and
//! `resolve`, which may run anywhere. A key resolves at once; a look at
//! every tab (src/behavior_map/look.rs) resolves in a task of its own, the
//! same way, so the server's task reads nothing for it.

use std::path::{Path, PathBuf};

use super::procinfo::Program;
use super::server::{Server, TAB_DIR};
use super::{PaneId, TabId};
use crate::diff::in_place;

/// Where a pane is, as the server holds it.
#[derive(Clone, Debug)]
pub struct PaneDir {
    /// Its tab's `@tab_dir`.
    tab_dir: Option<PathBuf>,
    /// Where its Claude last said it works, while that Claude is in front.
    said: Option<PathBuf>,
    program: Program,
}

impl PaneDir {
    /// Where its Claude or its program has it, there or not.
    fn own_as_said(&self) -> Option<PathBuf> {
        self.said.clone().or_else(|| self.program.cwd())
    }

    /// The directory its tab is about, there or not.
    fn as_said(&self) -> Option<PathBuf> {
        let tab_dir = self.tab_dir.clone().filter(|dir| dir.is_dir());
        tab_dir.or_else(|| self.own_as_said())
    }

    /// `as_said`, or its nearest ancestor that is there.
    pub fn there(&self) -> Option<PathBuf> {
        crate::util::nearest_existing(&self.as_said()?)
    }
}

/// The directory a tab's view keys read, as the server holds it.
#[derive(Clone, Debug)]
pub struct ViewDir {
    /// The narrow lone pane with views beside it (`Server::beside`), taking
    /// Notes' pane for a view, and taking it for the shell it quit to:
    /// which it is only its processes say.
    notes_up: Option<PaneDir>,
    notes_quit: Option<PaneDir>,
    /// The programs in the panes marked as Notes.
    notes: Vec<Program>,
    focused: Option<PaneDir>,
    focused_is_notes: bool,
    /// The directory the tab is named from.
    named: Option<PathBuf>,
    /// The tab's panes but Notes.
    others: Vec<PaneDir>,
}

impl ViewDir {
    /// The narrow lone pane's directory with views beside it, whichever pane
    /// has the focus, else `work`.
    pub fn resolve(&self) -> PathBuf {
        let quit = self.notes.iter().any(|p| in_place::notes_has_quit(*p));
        let lone = if quit {
            &self.notes_quit
        } else {
            &self.notes_up
        };
        lone.as_ref()
            .filter(|lone| in_place::is_work(lone.program))
            .and_then(PaneDir::there)
            .unwrap_or_else(|| self.work())
    }

    /// The directory the tab's work is in: the focused pane's, unless that
    /// pane is Notes beside the work, which runs in your home; then the one
    /// the tab is named from, its work pane's, else another pane's.
    pub fn work(&self) -> PathBuf {
        let work = self.focused_is_notes.then(|| {
            self.named
                .clone()
                .or_else(|| self.others.iter().find_map(PaneDir::there))
        });
        work.flatten()
            .or_else(|| self.focused.as_ref()?.there())
            .unwrap_or_else(crate::paths::home)
    }
}

impl Server {
    /// Where a pane is, for `PaneDir::there` to find.
    pub fn pane_place(&self, pane: PaneId) -> Option<PaneDir> {
        let slot = self.panes.get(&pane)?;
        let program = slot.pane.program();
        Some(PaneDir {
            tab_dir: self
                .tabs
                .get(&slot.tab)
                .and_then(|tab| tab.opts.get(TAB_DIR))
                .map(PathBuf::from),
            said: program
                .front
                .and_then(|group| self.agents.dir(pane, group))
                .map(Path::to_path_buf),
            program,
        })
    }

    /// Whether the Claude in front in `pane` works in `tree`: where it last
    /// said it does, or where its process runs.
    pub(crate) fn claude_works_in(&self, pane: PaneId, tree: &Path) -> bool {
        self.pane_place(pane).is_some_and(|place| {
            let Some(said) = place.said else {
                return false;
            };
            let dirs: Vec<PathBuf> = std::iter::once(said).chain(place.program.cwd()).collect();
            crate::worktree_sweep::is_open(tree, &dirs)
        })
    }

    /// The directory the view keys read for a tab with `pane` focused, for
    /// `ViewDir::resolve` to find.
    pub fn view_dir(&self, tab: TabId, pane: PaneId) -> ViewDir {
        let is_notes = |p: PaneId| {
            self.panes
                .get(&p)
                .is_some_and(|s| s.opts.contains_key("@notes_pane"))
        };
        let panes = self.panes_with_parked(tab);
        let lone = |quit: bool| {
            let view = |p| self.view_unless(p, |_| quit);
            self.pane_place(self.beside_by(tab, &view, &|_| true)?.lone)
        };
        ViewDir {
            notes_up: lone(false),
            notes_quit: lone(true),
            notes: panes
                .iter()
                .filter(|p| is_notes(**p))
                .filter_map(|p| Some(self.panes.get(p)?.pane.program()))
                .collect(),
            focused: self.pane_place(pane),
            focused_is_notes: is_notes(pane),
            named: self.tab_path(tab).map(Path::to_path_buf),
            others: panes
                .iter()
                .filter(|p| !is_notes(**p))
                .filter_map(|p| self.pane_place(*p))
                .collect(),
        }
    }

    /// The directory a pane's tab is about: its tab's `@tab_dir` while that
    /// directory is there (the review tab's PR worktree, whose Claude works
    /// from the main clone), else the pane's own (`pane_own_dir`). The
    /// tab's name, color and PR, and the keys that open something for this
    /// directory (M-v, M-d), read this one. Never a directory that no
    /// longer exists (a worktree removed under it), its nearest ancestor
    /// that does taking its place.
    pub fn pane_dir(&self, pane: PaneId) -> Option<PathBuf> {
        self.pane_place(pane)?.there()
    }

    /// The directory a program started from the pane starts in (a split, a
    /// new tab, a respawn): the pane's own, never the tab's `@tab_dir`, so
    /// nothing starts in a worktree of someone else's PR.
    pub fn pane_own_dir(&self, pane: PaneId) -> Option<PathBuf> {
        crate::util::nearest_existing(&self.pane_own_dir_as_said(pane)?)
    }

    /// The directory `pane_dir` names, which may no longer exist (a
    /// worktree removed under the pane) before it climbs to the nearest
    /// ancestor that does.
    pub fn pane_dir_as_said(&self, pane: PaneId) -> Option<PathBuf> {
        self.pane_place(pane)?.as_said()
    }

    /// The directory a pane is in as its Claude or its program has it:
    /// where its Claude last said it works, while that Claude is still in
    /// front, else the directory of its program (`Pane::cwd`), whose
    /// process stays in the directory it started in.
    pub(crate) fn pane_own_dir_as_said(&self, pane: PaneId) -> Option<PathBuf> {
        self.pane_place(pane)?.own_as_said()
    }
}

//! A pane's program ended and another started in the same pane, as tmux's
//! `respawn-pane` did: the pane keeps its id, its place in its tab, its size
//! and its options, so whatever names it (a hook's `SWITCHBOARD_PANE`, a
//! tab's `@claude_pane`, a note) still names it. The skills handed a tab
//! over this way (/wt to the worktree command that opens the work,
//! queue-and-clean to `claude --resume` in the main clone), and the Slack
//! relay starts itself again in the tab it left at a shell.
//!
//! As with tmux, a pane whose program still runs is refused unless `-k`
//! says to end it. The old program is hung up as closing its pane would and
//! let go of; it goes on ending in the background, and what it writes
//! meanwhile, and its end, carry its own generation (`Pane::generation`),
//! which the server drops, so its end never closes the pane the new one now
//! runs in.
//!
//! What the server knew of the old program goes with it: Claude's state in
//! the pane (a new session says its own), what the sidebar read of it, the
//! pictures it gave the terminal (src/mux/sixel), and the options that
//! belong to the program rather than the pane
//! (`PROGRAM_MARKS`), so a shell started where Notes ran isn't taken for
//! Notes, nor allowed what Notes was. The tab's `@tab_dir` goes too: the
//! tab is handed to other work, which is about the directory it starts in.
//!
//! Claude resumed (`claude --resume`) in a pane whose worktree `item-done`
//! cleared (`@cleared_worktree`) has that worktree checked again off the
//! server's task, and is refused when something would be lost; else the
//! worktree goes once the old Claude has ended and before the new one starts
//! (src/cmd/leave_worktree.rs). Only that mark names what is removed, never
//! the command.
//!
//! Handed a worktree's work (`wt`, `wtb`), it takes `@land` from
//! Settings' `land_without_asking` as a new tab opening one does.

use std::path::{Path, PathBuf};

use anyhow::{Result, anyhow, bail};

use tokio::sync::oneshot;

use super::PaneId;
use super::commands::Args;
use super::part::CtxExt;
use super::server::{Answer, Reply, Server};
use crate::cmd::leave_worktree::{CLEARED, Cleared};
use crate::sidebar::Sidebar;

/// Pane options that say what the program in it is or may do, set by that
/// program or by whoever started it: the notes app (`@notes_pane`), Notes in easy mode
/// taking the Cmd keys (`@notes_cmd_keys`), the note Notes shows
/// (`@notes_open`), the diff or Notes handing the pane resize keys back
/// (`@resize_keys`, src/extras), a program allowed to pass
/// kitty's graphics commands to the terminal (`@allow_passthrough`), and the
/// mouse pointer's shape an app names over its pane (`@pointer`,
/// crates/ui/src/pointer.rs), and a ticket view's mark and the ticket it
/// reads (`@ticket_view`, `@ticket_view_id`, which M-l opens), the PR
/// view's (`@pr_view`), and a link
/// view's mark and link (`@link_view`, `@link_url`), the browser view's
/// (`@browse_view`), a file's view beside the pane (`@view_file`, `@view_file_path`), the checks view's and a
/// CI log's marks (`@checks_view`, `@ci_log`), and a view's following
/// (`@view_follows`, src/views/again.rs), and what the diff's cursor is on
/// (`@diff_here`, which M-c pastes into the tab's Claude), and the worktree
/// `item-done` cleared for this Claude's restart to remove
/// (`@cleared_worktree`). They go
/// when the program does: at a respawn, and when a restart brings the pane
/// back as a shell.
pub const PROGRAM_MARKS: &[&str] = &[
    "@notes_pane",
    "@notes_cmd_keys",
    "@notes_open",
    "@allow_passthrough",
    crate::ui::pointer::PANE_OPTION,
    "@resize_keys",
    crate::views::TICKET_ID,
    crate::views::TICKET_VIEW,
    crate::views::PR_VIEW,
    crate::views::LINK_VIEW,
    crate::views::LINK_URL,
    crate::views::VIEW_FOLLOWS,
    crate::code::serve::CODE_VIEW,
    crate::behavior_map::serve::BEHAVIOR_MAP_VIEW,
    crate::behavior_map::serve::BEHAVIOR_MAP_DIR,
    // The browser view's, by name, so a build without it drops it too.
    "@browse_view",
    crate::views::file_beside::VIEW_FILE,
    crate::views::file_beside::VIEW_FILE_PATH,
    crate::views::serve::CHECKS_VIEW,
    crate::views::again::CI_LOG,
    crate::diff::HERE,
    CLEARED,
];

/// The tab options about the work a tab was doing, which go when it is
/// handed to other work: its directory, a sealed review's try, and the
/// ticket chosen for it.
pub const HANDED_OVER: &[&str] = &[
    super::server::TAB_DIR,
    crate::views::TAB_TICKET,
    crate::usage::serve::SEALED_REVIEW,
    crate::usage::serve::SEALED_REVIEW_FETCH,
];

/// The tab options a move in place takes off besides `HANDED_OVER`: the
/// name it was given, the PR picked for it, and its marks to land without
/// asking.
pub const MOVED_IN_PLACE: &[&str] = &[
    "@tab_name",
    crate::tabs::serve::KEPT_NAME,
    crate::tabs::serve::KEPT_FROM,
    crate::tabs::serve::KEPT_BY,
    crate::tabs::serve::KEPT_IN,
    crate::tabs::prs::CURRENT,
    super::server::LAND,
    super::server::LAND_WORK,
];

/// A Claude's restart waiting on the check of the worktree it removes.
pub struct Leaving {
    pane: PaneId,
    dir: PathBuf,
    /// What resumes the conversation.
    command: Vec<String>,
    cleared: Cleared,
}

impl Server {
    /// `clear-worktree <cleared>`, which `item-done` alone asks, once nothing
    /// in the worktree would be lost: kept on the caller's pane for its
    /// restart to remove, when that pane's Claude works in it.
    pub(super) fn cmd_clear_worktree(
        &mut self,
        rest: &[String],
        caller: Option<PaneId>,
    ) -> std::result::Result<Reply, String> {
        let pane = caller.ok_or("clear-worktree: run it in a Switchboard pane")?;
        let json = rest.first().ok_or("clear-worktree: which worktree?")?;
        let cleared: Cleared =
            serde_json::from_str(json).map_err(|e| format!("clear-worktree: {e}"))?;
        if !self.claude_works_in(pane, &cleared.tree) {
            return Err(format!(
                "clear-worktree: {pane}'s Claude doesn't work in {}",
                cleared.tree.display()
            ));
        }
        self.set_pane_opt(pane, CLEARED, Some(json));
        Ok(Reply::ok(""))
    }

    /// Takes a `respawn-program` that resumes Claude in a pane with a
    /// cleared worktree, checked again off this task before anything ends
    /// (`respawn_checked`), or gives back the reply of any other command.
    pub(super) fn respawn_asked(
        &mut self,
        args: &[String],
        cwd: &Path,
        caller: Option<&str>,
        reply: oneshot::Sender<Answer>,
    ) -> Option<oneshot::Sender<Answer>> {
        let Some(leaving) = self.leaving(args, cwd, caller) else {
            return Some(reply);
        };
        let cleared = leaving.cleared.clone();
        self.in_background(
            move || cleared.check(),
            move |ctx, found| {
                let done = ctx.respawn_checked(leaving, found);
                let answer = done.map_or_else(Reply::fail, |()| Reply::ok(""));
                let _ = reply.send(Answer::Reply(answer));
            },
        );
        None
    }

    /// A restart that removes a worktree; `None` for any other command, one
    /// refused included, which `command` then refuses.
    fn leaving(&self, args: &[String], cwd: &Path, caller: Option<&str>) -> Option<Leaving> {
        let (name, rest) = args.split_first()?;
        if name != "respawn-program" {
            return None;
        }
        let from = caller
            .and_then(|p| p.parse::<PaneId>().ok())
            .filter(|p| self.panes.contains_key(p));
        if caller.is_some() && self.refuse_by_hand(name, rest, from).is_err() {
            return None;
        }
        let a = Args::parse(rest, "tc").ok()?;
        let pane = self.pane_from(&a, from).ok()?;
        let (program, words) = a.rest.split_first()?;
        if program != "claude" || !crate::cmd::respawn::allowed(program, words) {
            return None;
        }
        let kept = self.panes.get(&pane)?.opts.get(CLEARED)?;
        let cleared: Cleared = serde_json::from_str(kept).ok()?;
        let outside = |d: &PathBuf| !d.starts_with(&cleared.tree);
        Some(Leaving {
            pane,
            dir: a
                .value('c')
                .map(|d| super::commands::resolve(cwd, d))
                .filter(outside)
                .unwrap_or_else(|| cleared.main.clone()),
            command: crate::cmd::respawn::command_for(
                program,
                words,
                crate::setup::plugin::statusline_wanted,
            ),
            cleared,
        })
    }

    /// The worktree checked: Claude ended, and started again once the
    /// worktree is removed, or kept running and told what would be lost.
    pub(crate) fn respawn_checked(
        &mut self,
        leaving: Leaving,
        found: std::result::Result<(), String>,
    ) -> std::result::Result<(), String> {
        let Leaving {
            pane,
            dir,
            command,
            cleared,
        } = leaving;
        found.map_err(|why| {
            format!(
                "the worktree {} has changed since item-done cleared it, so nothing was restarted or removed ({why}); undo that and run this again, or land it and run switchboard item-done first",
                cleared.name()
            )
        })?;
        let slot = self
            .panes
            .get(&pane)
            .ok_or_else(|| format!("no pane {pane}"))?;
        let pids: Vec<u32> = [slot.pane.pid(), slot.pane.foreground_pgid()]
            .into_iter()
            .flatten()
            .collect();
        let exe = crate::util::exe().map_err(|e| format!("{e:#}"))?;
        let command = cleared.then(&exe, &pids, command);
        self.respawn_pane(pane, Some(dir), Some(command), true)
            .map_err(|e| format!("{e:#}"))
    }

    /// Ends `pane`'s program (with `kill`; without, one still running is
    /// refused) and starts `command` in its place (the login shell when
    /// `None`), in `cwd` (the pane's directory when `None`), at the pane's
    /// size.
    pub fn respawn_pane(
        &mut self,
        pane: PaneId,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        kill: bool,
    ) -> Result<()> {
        self.respawn(pane, cwd, command, kill, true)
    }

    /// `respawn_pane` for a view read again in its own place: the program
    /// replaced, the tab not handed to other work, so what it is about and
    /// the views beside it stay.
    pub fn replace_program(&mut self, pane: PaneId, command: Option<Vec<String>>) -> Result<()> {
        self.respawn(pane, None, command, true, false)
    }

    fn respawn(
        &mut self,
        pane: PaneId,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        kill: bool,
        handed_over: bool,
    ) -> Result<()> {
        let slot = self
            .panes
            .get(&pane)
            .ok_or_else(|| anyhow!("no pane {pane}"))?;
        if !kill && slot.pane.running() {
            bail!("pane {pane} is still running its program (-k ends it)");
        }
        let tab = slot.tab;
        let (cols, rows) = slot.pane.size();
        let cwd = cwd.or_else(|| self.pane_own_dir(pane));
        let work = command.as_deref().is_some_and(crate::worktree::opens_work);
        let fresh = self.start_program(pane, cwd, command, cols, rows)?;
        let slot = self.panes.get_mut(&pane).expect("checked above");
        let mut old = std::mem::replace(&mut slot.pane, fresh);
        old.kill();
        drop(old);
        slot.copy = None;
        slot.opts
            .retain(|name, _| !PROGRAM_MARKS.contains(&name.as_str()));
        self.part_mut::<super::sixel::Sixel>().forget_images(pane);
        // A browser view replaced takes its frames with it, its images
        // deleted from the terminals that hold them.
        self.frames_pane_gone(pane);
        // The tab is handed to other work (/wt, queue-and-clean's
        // resume): the directory it was about goes with what it was doing.
        if handed_over {
            self.hand_over_tab(tab, pane);
        }
        // Handed a worktree's work (/wt), it lands without asking as
        // Settings' land_without_asking says.
        if work {
            self.land_as_set(tab);
        }
        self.agents.restarted(pane);
        self.part_mut::<Sidebar>().panes.remove(&pane);
        self.part_mut::<Sidebar>().stale = true;
        self.name_tab(tab);
        self.dirty_tab(tab);
        Ok(())
    }

    /// The tab handed to other work: the options about what it was doing
    /// (`HANDED_OVER`) taken off, and a ticket view beside `keep`, showing
    /// the old work's ticket, closed.
    pub(crate) fn hand_over_tab(&mut self, tab: super::TabId, keep: PaneId) {
        if let Some(t) = self.tabs.get_mut(&tab) {
            for name in HANDED_OVER {
                t.opts.remove(*name);
            }
        }
        self.app_views_on_ticket(tab, None);
        let views: Vec<PaneId> = crate::views::Views::ticket_views_shown(self, tab)
            .into_iter()
            .filter(|v| *v != keep)
            // A live view, not a shell a restart brought back in its place.
            .filter(|v| {
                self.panes
                    .get(v)
                    .is_some_and(|s| s.opts.contains_key(crate::views::TICKET_ID))
            })
            .collect();
        for view in views {
            // The pane in front stays in front, though closing a view in
            // another's place gives that place, and the focus, back.
            // Set as the tab's own pane in front, never by focus_pane, which
            // would bring a tab in the background to the front.
            // Its zoom and its last pane stay too, the view's place in them
            // taken by the pane it stood in for.
            let before = self
                .tabs
                .get(&tab)
                .map(|t| (t.active, t.last_pane, t.zoomed));
            let restored = self.parked_of(view);
            self.kill_pane(view);
            if let Some((active, last, zoomed)) = before
                && let Some(t) = self.tabs.get_mut(&tab)
            {
                // The view in front gives the front to whichever pane took it.
                if active != view && self.panes.contains_key(&active) {
                    t.active = active;
                }
                t.last_pane = last.and_then(|l| if l == view { restored } else { Some(l) });
                let rezoom = t.zoomed != zoomed;
                t.zoomed = zoomed;
                if rezoom {
                    self.relayout(tab);
                }
            }
        }
    }

    /// The server's `move-in-place`, which `worktree-from-pr --in-place`
    /// alone asks, for the tab it runs in.
    pub(crate) fn cmd_move_in_place(
        &mut self,
        caller: Option<PaneId>,
    ) -> std::result::Result<super::server::Reply, String> {
        let pane = caller.ok_or("move-in-place: run it in a Switchboard pane")?;
        self.move_in_place(pane).map_err(|e| format!("{e:#}"))?;
        Ok(super::server::Reply::ok(""))
    }

    /// The tab of `pane` handed to a worktree its Claude moves into itself
    /// (/wtpr, through `worktree-from-pr --in-place`), keeping its program:
    /// handed over as a respawn hands it (`hand_over_tab`), and its name,
    /// its PR picked from those its session opened and its marks to land
    /// taken off too, so it takes the new branch's PR, name and directory,
    /// and no landing authorization into it. A tab of autopilot's is let go
    /// as one closed before it landed: autopilot told so (its issue's claim
    /// released, its item free to take again) and every mark of its taken
    /// off, so the move is never counted as the item's work.
    pub fn move_in_place(&mut self, pane: PaneId) -> Result<()> {
        let tab = self
            .panes
            .get(&pane)
            .map(|slot| slot.tab)
            .ok_or_else(|| anyhow!("no pane {pane}"))?;
        self.hand_over_tab(tab, pane);
        if let Some(opts) = self
            .tabs
            .get(&tab)
            .map(|t| t.opts.clone())
            .filter(|opts| opts.contains_key(crate::autopilot::OPENED))
        {
            self.notify(move |this: &mut crate::autopilot::Autopilot, _| this.tab_closing(&opts));
        }
        if let Some(t) = self.tabs.get_mut(&tab) {
            t.opts.retain(|name, _| {
                !MOVED_IN_PLACE.contains(&name.as_str()) && !name.starts_with("@autopilot")
            });
        }
        self.part_mut::<Sidebar>().stale = true;
        self.name_tab(tab);
        self.dirty_tab(tab);
        Ok(())
    }
}

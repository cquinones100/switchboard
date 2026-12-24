//! The behavior map view opened beside a tab's pane, as every view key
//! opens one: M-p's "Show this tab's behavior map" takes the side panel
//! beside a narrow lone pane, else the pane's place, and gives the view the
//! keys, as M-m does, which closes it again; `switchboard behavior-map show`, which the skill runs once the
//! first event is recorded, takes the side panel only and leaves the keys
//! where they were, so Claude's pane is never hidden or the typing in it
//! cut off, saying so where there is no room. The view's pane is marked
//! `@behavior_map`, with the folder it reads in `@behavior_map_dir`, so
//! opening it again for the
//! same folder leaves it be and for another reads that one in its place.
//! Nothing here reads a file: the view finds the history itself.

use std::path::Path;

use crate::mux::part::Ctx;
use crate::mux::server::{ClientId, Reply, Server};
use crate::mux::{PaneId, TabId};

/// The option marking the view's pane.
pub const BEHAVIOR_MAP_VIEW: &str = "@behavior_map";
/// The folder the view's pane reads.
pub const BEHAVIOR_MAP_DIR: &str = "@behavior_map_dir";

/// How the view is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// From M-p or M-m: in the pane's place where the side panel has no room,
    /// and given the keys.
    ByYou,
    /// From the command: in the side panel alone, the keys left where
    /// they were.
    Beside,
}

/// The map open in a tab, for any folder. Found here rather than by
/// `Views::marked_in`, since M-p's command runs with the views' part taken
/// out of the registry.
pub fn open_in(ctx: &dyn Ctx, tab: TabId) -> Option<PaneId> {
    ctx.tab(tab)?.layout.panes().into_iter().find(|p| {
        ctx.panes()
            .get(p)
            .is_some_and(|s| s.opts.get(BEHAVIOR_MAP_VIEW).is_some_and(|v| v == "1"))
    })
}

/// M-p's "Show this tab's behavior map", and with `toggle` M-m, which
/// closes a map open in the tab, for any folder, whichever pane has the
/// focus.
pub fn by_you(ctx: &mut dyn Ctx, client: ClientId, toggle: bool) {
    if !crate::settings::is_on(crate::settings::Key::BEHAVIOR_MAP) {
        ctx.say(Some(client), crate::behavior_map::OFF);
        return;
    }
    let Some(pane) = ctx.current_pane(client) else {
        return;
    };
    let Some(tab) = ctx.pane_tab(pane) else {
        return;
    };
    if toggle && let Some(view) = open_in(ctx, tab) {
        if !ctx.shows_again(client, view) {
            crate::views::Views::close_view(ctx, view);
        }
        return;
    }
    let dir = ctx.view_dir(tab, pane).resolve();
    if let Err(e) = open(ctx, Some(client), tab, pane, &dir, Opening::ByYou) {
        ctx.say(Some(client), &e);
    }
}

/// The view for the task's folder `dir` beside `pane`; what to say, if
/// anything.
pub fn open(
    ctx: &mut dyn Ctx,
    client: Option<ClientId>,
    tab: TabId,
    pane: PaneId,
    dir: &Path,
    opening: Opening,
) -> Result<(), String> {
    let pane = crate::views::Views::work_pane(ctx, tab, pane);
    let dir_text = dir.display().to_string();
    let command = vec![
        crate::views::exe(),
        "behavior-map".into(),
        "view".into(),
        dir_text.clone(),
    ];
    let mark = |ctx: &mut dyn Ctx, view: PaneId| {
        if let Some(slot) = ctx.pane_mut(view) {
            slot.opts.insert(BEHAVIOR_MAP_VIEW.into(), "1".into());
            slot.opts.insert(BEHAVIOR_MAP_DIR.into(), dir_text.clone());
        }
    };
    if let Some(old) = open_in(ctx, tab) {
        let read = ctx
            .pane(old)
            .and_then(|s| s.opts.get(BEHAVIOR_MAP_DIR).cloned());
        // Claude never takes a map open for another folder, which may be
        // yours: it says so, for you to close.
        if read.as_deref() != Some(dir_text.as_str()) && opening == Opening::Beside {
            return Err(format!(
                "A behavior map of {} is open beside the pane: close it (q) to show this one",
                read.unwrap_or_default()
            ));
        }
        if read.as_deref() != Some(dir_text.as_str()) {
            ctx.replace_program(old, Some(command))
                .map_err(|e| format!("Couldn't open the behavior map: {e}"))?;
            mark(ctx, old);
        }
        if opening == Opening::ByYou {
            if let Some(client) = client {
                ctx.uncover(client, old);
            }
            ctx.focus_pane(old);
        }
        return Ok(());
    }
    // Opened by Claude, it takes only an empty side panel, never closing a
    // view you may be reading there.
    let taken = match opening {
        Opening::ByYou => ctx.take_side_panel(tab, "behavior-map", command.clone(), client),
        Opening::Beside => None,
    };
    let view = match taken {
        Some(opened) => opened,
        None if opening == Opening::ByYou || ctx.side_panel_spare(tab) => {
            ctx.open_in_place(pane, "behavior-map", command, client)
        }
        None => {
            return Err(
                "No empty room beside the pane for the behavior map, which leaves a view there open: M-p's \"Show this tab's behavior map\" opens it in the pane's place".into(),
            );
        }
    }
    .map_err(|e| format!("Couldn't open the behavior map: {e}"))?;
    mark(ctx, view);
    if opening == Opening::Beside {
        ctx.focus_pane(pane);
    }
    Ok(())
}

impl Server {
    /// `behavior-map-show [dir]`: the map beside the caller's pane, the
    /// keys left with it.
    pub(crate) fn cmd_behavior_map(
        &mut self,
        args: &[String],
        cwd: &std::path::Path,
        caller: Option<PaneId>,
    ) -> Reply {
        if !crate::settings::is_on(crate::settings::Key::BEHAVIOR_MAP) {
            return Reply::fail(crate::behavior_map::OFF);
        }
        let Some(pane) = caller else {
            return Reply::fail("behavior-map-show: run it in a pane, beside which it opens");
        };
        let Some(tab) = self.pane_tab(pane) else {
            return Reply::fail("behavior-map-show: the pane is in no tab");
        };
        let dir = match args {
            [] => cwd.to_path_buf(),
            [dir] => crate::mux::commands::resolve(cwd, dir),
            _ => return Reply::fail("usage: behavior-map-show [dir]"),
        };
        let client = self.press_client(Some(pane));
        // Claude may run this in a tab behind the one you are typing in: the
        // view opens and the keys stay with Claude's pane without bringing
        // its tab to the front, as the views opened beside a new tab do.
        self.opening_beside = true;
        let opened = self.with(|_: &mut crate::views::Views, ctx| {
            open(ctx, client, tab, pane, &dir, Opening::Beside)
        });
        self.opening_beside = false;
        if opened.is_ok() {
            self.beside_done(tab);
        }
        match opened {
            Ok(()) => Reply::ok(""),
            Err(e) => Reply::fail(e),
        }
    }
}

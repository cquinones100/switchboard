//! The server's side of the diff: what M-d and the palette's diff commands
//! do, as tmux.conf bound them (M-d to pane-in-place.sh's `open diffview`,
//! the palette's to `open lazygit`, `side`, `full`, and the keys pressed in
//! the diff for its story and a question), mission control's "Its diff" and
//! "lazygit" on a tab (daemon.js's `openTool`), and the story told ahead for
//! each tab's new commit, looked for on the server's tick.
//!
//! lazygit stands in a pane's place as the diff does, when it is installed
//! (it is a program of its own, which Switchboard doesn't ship); asked for
//! again in it, or in the pane beside it, it is sent C-c, its own quit,
//! rather than closed, since q would be typed into a commit message.
//!
//! M-d opens `switchboard diff` in the pane's place, in the pane's
//! directory; the program works out the base itself (fetching it while it
//! says so on its own screen), so the key never waits on the network. With
//! nothing to show (no commits past the base, and nothing uncommitted), the program has the workspace say so in its
//! box (`switchboard say`) and closes, giving the pane its place back, as
//! pane-in-place.sh said so rather than open the diff.
//! Pressed again in the diff, or in the pane the diff stands in for beside
//! it, it closes the diff, which gives the pane its place back.

use crate::settings::Key;
use std::path::PathBuf;

use super::ahead;
use super::commands::*;
use super::in_place::IN_PLACE;
use crate::mux::keys::Action;
use crate::mux::part::{Ctx, CtxExt, Part};
use crate::mux::server::ClientId;
use crate::mux::{PaneId, TabId};
use crate::{paths, settings, util};

/// The diff's name in `@in_place`.
pub const TOOL: &str = "diff";
/// lazygit's.
pub const LAZYGIT: &str = "lazygit";

/// The program to run in the diff's pane: this binary.
fn exe() -> String {
    crate::util::exe()
        .ok()
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "switchboard".into())
}

/// The diff and lazygit on the server: their keys and the tick that
/// follows the diff's settings.
#[derive(Default)]
pub struct Diff;

impl Part for Diff {
    fn manifest() -> switchboard_plugin_api::Manifest {
        super::manifest()
    }

    fn run(&mut self, ctx: &mut dyn Ctx, client: ClientId, name: &str, _pane: Option<PaneId>) {
        self.command(ctx, client, name);
    }

    fn name(&self) -> &'static str {
        "the diff"
    }

    fn stateless() -> Option<Self> {
        Some(Diff)
    }

    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        self.tick(ctx);
    }
}

impl Diff {
    /// A diff command, from its key or the palette.
    pub fn command(&mut self, ctx: &mut dyn Ctx, client: ClientId, name: &str) {
        match name {
            DIFF => self.toggle_diff(ctx, client, false),
            WORKING_TREE => self.toggle_diff(ctx, client, true),
            TOOL_BESIDE => ctx.tool_beside(client, true),
            TOOL_ALONE => ctx.tool_beside(client, false),
            // Pressed in the diff after C-\ C-n, which takes it back to its
            // own keys from a box being typed in, as tmux.conf's palette
            // entries pressed them in Neovim: S-F10 opens its menu, whose
            // search finds Copy the story as Markdown.
            COPY_STORY => self.press_in_diff(ctx, client, b"\x1c\x0e\x1b[21;2~/markdown\r"),
            LAZYGIT => self.toggle_lazygit(ctx, client),
            CLEAR_CACHE => self.clear_diff_cache(ctx, client),
            _ => {}
        }
    }

    /// M-p's "Clear this tab's diff cache": after a yes, what M-d's diff
    /// keeps of the tab's branch removed (`clear`), off the server's task,
    /// in the directory the tab is named from, so Notes beside it clears
    /// the tab's work, and said in a box.
    fn clear_diff_cache(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let tab = ctx
            .clients()
            .get(&client)
            .and_then(|c| ctx.session(&c.session))
            .map(|s| s.current);
        let dir = tab
            .and_then(|t| ctx.tab_path(t))
            .map(std::path::Path::to_path_buf)
            .or_else(|| ctx.current_pane(client).and_then(|p| ctx.pane_dir(p)))
            .unwrap_or_else(paths::home);
        ctx.ask(
            client,
            crate::ui::Confirm::new("Clear this tab's diff cache?"),
            move |server, client, yes| {
                if !yes {
                    return;
                }
                server.off_task(
                    client,
                    move || super::clear::clear(&dir),
                    |server, client, done| {
                        let said = match done {
                            Ok(done) => super::clear::words(&done),
                            Err(why) => why,
                        };
                        server.say(Some(client), &said);
                    },
                );
            },
        );
    }

    /// The pane of tool `name` for the pane a client is in: itself, or the
    /// tool standing in for it beside it.
    fn tool_here(&self, ctx: &dyn Ctx, client: ClientId, name: &str) -> Option<PaneId> {
        let pane = ctx.current_pane(client)?;
        let tool = ctx.tool_for(pane)?;
        (ctx.pane(tool)?.opts.get(IN_PLACE)? == name && ctx.runs_tool(tool)).then_some(tool)
    }

    /// The diff's pane for the pane a client is in.
    pub(crate) fn here(&self, ctx: &dyn Ctx, client: ClientId) -> Option<PaneId> {
        self.tool_here(ctx, client, TOOL)
    }

    /// lazygit in place of the pane, or quit with its own C-c, whether the
    /// server put it there or it was started in the pane by hand, as
    /// tmux.conf's binding checked the pane's command too.
    fn toggle_lazygit(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let by_hand = ctx.current_pane(client).filter(|p| {
            ctx.panes()
                .get(p)
                .and_then(|s| s.pane.foreground_command())
                .is_some_and(|c| c == LAZYGIT)
        });
        if let Some(lazygit) = self.tool_here(ctx, client, LAZYGIT).or(by_hand) {
            if !ctx.uncover(client, lazygit)
                && let Some(slot) = ctx.pane_mut(lazygit)
            {
                let _ = slot.pane.write(b"\x03");
            }
            return;
        }
        if util::which(LAZYGIT).is_none() {
            ctx.say(
                Some(client),
                "lazygit isn't installed.\n\nIt is at github.com/jesseduffield/lazygit (brew install lazygit on a Mac), and opens here once it is on your PATH.",
            );
            return;
        }
        let Some(focused) = ctx.current_pane(client) else {
            return;
        };
        let Some(tab) = ctx.pane_tab(focused) else {
            return;
        };
        // Like M-v, lazygit takes the side panel from the views beside a
        // narrow lone pane, on the pane's directory whichever pane has the
        // focus. Decided before anything closes.
        let pane = Self::side_or(ctx, tab, focused);
        // lazygit runs the repository's own commands (its hooks, its
        // config's), so never on a worktree of someone else's PR: its own
        // directory or the tab's, in the review folder or marked so, read
        // without running git, on the server's task (src/trust.rs).
        let tab_dir = ctx
            .pane_tab(pane)
            .and_then(|tab| ctx.tab_opt(tab, crate::mux::server::TAB_DIR))
            .map(PathBuf::from);
        let untrusted = [ctx.pane_own_dir(pane), tab_dir]
            .into_iter()
            .flatten()
            .find(|d| crate::trust::is_untrusted_without_git(d));
        if let Some(dir) = untrusted {
            ctx.say(
                Some(client),
                &format!(
                    "{} holds a PR wtpr --untrusted set up, so lazygit isn't opened there: it would run the repository's own commands.\n\nM-d shows its diff.",
                    paths::tilde(&dir)
                ),
            );
            return;
        }
        let command = crate::setup::lazygit::command();
        let opened = match ctx.take_side_panel(tab, LAZYGIT, command.clone(), Some(client)) {
            Some(opened) => opened,
            None => ctx.open_in_place(pane, LAZYGIT, command, Some(client)),
        };
        if let Err(e) = opened {
            ctx.say(Some(client), &format!("Couldn't open lazygit: {e:#}"));
        }
    }

    /// Mission control's "Its diff" and "lazygit" on a tab: the tab gone
    /// to, and the tool put in its pane's place, unless it is there
    /// already.
    pub fn tool_in_tab(&mut self, ctx: &mut dyn Ctx, client: ClientId, tab: TabId, lazygit: bool) {
        ctx.mission_go(client, tab);
        self.tool_in_front(ctx, client, lazygit);
    }

    /// The diff or lazygit in the place of the pane in front, unless it is
    /// there already: what mission control's menu on a tab and the
    /// sidebar's `d` and `L` do once at the tab.
    pub fn tool_in_front(&mut self, ctx: &mut dyn Ctx, client: ClientId, lazygit: bool) {
        let name = if lazygit { LAZYGIT } else { TOOL };
        if let Some(tool) = self.tool_here(ctx, client, name) {
            ctx.uncover(client, tool);
            return;
        }
        if lazygit {
            self.toggle_lazygit(ctx, client);
        } else {
            self.toggle_diff(ctx, client, false);
        }
    }

    /// Which of the diff's commands the palette lists for a client: those
    /// for the diff (`#diffview`) only while its pane has the diff in it,
    /// as palette.sh's filter listed them, and "side" and "full" only where a tool stands in for a pane. Any
    /// other action is listed.
    pub fn palette(&self, ctx: &dyn Ctx, client: ClientId) -> impl Fn(&Action) -> bool + use<> {
        let diff = self.here(ctx, client).is_some();
        let tool = ctx
            .current_pane(client)
            .and_then(|p| ctx.tool_for(p))
            .is_some();
        move |action| match action {
            Action::Part(name) if name == COPY_STORY => diff,
            Action::Part(name) if name == TOOL_BESIDE || name == TOOL_ALONE => tool,
            _ => true,
        }
    }

    fn press_in_diff(&mut self, ctx: &mut dyn Ctx, client: ClientId, keys: &[u8]) {
        match self.here(ctx, client) {
            Some(pane) => {
                if let Some(slot) = ctx.pane_mut(pane) {
                    let _ = slot.pane.write(keys);
                }
            }
            None => ctx.say(Some(client), "No diff in this pane: M-d opens one"),
        }
    }

    /// The pane a tool opens for: the narrow lone pane with views beside
    /// it (`beside`), whichever pane has the focus, else `focused`.
    fn side_or(ctx: &dyn Ctx, tab: TabId, focused: PaneId) -> PaneId {
        ctx.beside(tab).map_or(focused, |b| b.lone)
    }

    /// M-d: the branch's diff in place of the pane, or closed; with
    /// `working`, the working tree's changes instead (M-p's command).
    /// Beside a narrow lone pane, it takes the place of the views there,
    /// as M-v does, on the pane's directory.
    fn toggle_diff(&mut self, ctx: &mut dyn Ctx, client: ClientId, working: bool) {
        if let Some(diff) = self.here(ctx, client) {
            // One under the client's own view of a PR or a ticket comes back.
            if !ctx.uncover(client, diff) {
                ctx.kill_pane(diff);
            }
            return;
        }
        let Some(focused) = ctx.current_pane(client) else {
            return;
        };
        let Some(tab) = ctx.pane_tab(focused) else {
            return;
        };
        let pane = Self::side_or(ctx, tab, focused);
        let mut dir = ctx.pane_dir(pane).unwrap_or_else(paths::home);
        // A PR you picked among the tab's (src/tabs/prs.rs) opens where its
        // branch is checked out; where it isn't, the tab's own work opens,
        // and a box says why.
        if let Some(pr) = ctx.tab_picked_pr_elsewhere(tab) {
            match ctx.checkout_of_pr(&pr) {
                Ok(there) => dir = there,
                Err(why) => ctx.say(Some(client), &format!("{why}; this tab's own diff instead")),
            }
        }
        if crate::tabs::git::locate(&dir).is_none() {
            ctx.say(
                Some(client),
                &format!("Not in a git repository: {}", paths::tilde(&dir)),
            );
            return;
        }
        let mut command = vec![exe(), "diff".into()];
        if working {
            command.push("--working".into());
        }
        // The keys bound to moving a pane's divider left or right, which
        // set its file list's width while the list has the keys.
        command.extend(self.resize_flags(ctx));
        if ctx.tab_prs(tab).len() > 1 {
            command.push("--several".into());
        }
        command.push(dir.to_string_lossy().into_owned());
        let opened = match ctx.take_side_panel(tab, TOOL, command.clone(), Some(client)) {
            Some(opened) => opened,
            None => ctx.open_in_place(pane, TOOL, command, Some(client)),
        };
        if let Err(e) = opened {
            ctx.say(Some(client), &format!("Couldn't open the diff: {e:#}"));
        }
    }

    /// `--resize-key <key> <columns>` for each key bound, without the
    /// prefix, to moving a pane's divider left or right (left negative), in
    /// the keys' order, for every way the server starts a diff.
    pub(crate) fn resize_flags(&self, ctx: &dyn Ctx) -> Vec<String> {
        use crate::mux::Direction;
        let mut keys: Vec<(String, i32)> = ctx
            .bindings()
            .root
            .iter()
            .filter_map(|(key, action)| match action {
                // One bound to no columns moves nothing.
                Action::Resize(_, 0) => None,
                Action::Resize(Direction::Left, n) => Some((key.notation(), -i32::from(*n))),
                Action::Resize(Direction::Right, n) => Some((key.notation(), i32::from(*n))),
                _ => None,
            })
            .collect();
        keys.sort();
        keys.into_iter()
            .flat_map(|(key, columns)| ["--resize-key".to_string(), key, columns.to_string()])
            .collect()
    }

    /// On the server's tick: the story of a tab's new commit told ahead,
    /// when the settings want it, and not while you're away (the daemon's
    /// `whenHere`). A tab's directory each, in the tabs' order, as
    /// story-ahead.js walked `tab.path`.
    fn tick(&mut self, ctx: &mut dyn Ctx) {
        if !ahead::due()
            || !ahead::wanted()
            || ctx.away()
            || tokio::runtime::Handle::try_current().is_err()
        {
            return;
        }
        // Each tab's own directory, the one it is named after, as
        // story-ahead.js read each tab's path: not every pane's, which would
        // tell stories for branches no tab is about.
        // With each, its tab's plan note, the story's context when the
        // diff_story_plan setting lets the story read it.
        let with_plan = settings::is_on(Key::DIFF_STORY_PLAN);
        let mut dirs: Vec<(PathBuf, String)> = Vec::new();
        for s in ctx.sessions() {
            for tab in &s.tabs {
                // Not a worktree of someone else's PR: its story is told
                // only when you open its diff and ask.
                if let Some(dir) = ctx.tab_path(*tab).map(PathBuf::from)
                    && !crate::trust::in_review_dir(&dir)
                    && !dirs.iter().any(|(d, _)| *d == dir)
                {
                    let plan = with_plan
                        .then(|| ctx.tab_opt(*tab, crate::notes::serve::PLAN_NOTE))
                        .flatten()
                        .unwrap_or_default();
                    dirs.push((dir, plan));
                }
            }
        }
        let exe = exe();
        tokio::task::spawn_blocking(move || ahead::story_ahead(&dirs, &exe));
    }
}

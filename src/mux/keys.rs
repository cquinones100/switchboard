//! Key bindings: which key does what. The defaults are the multiplexer keys
//! tmux.conf bound (moving between panes and tabs, splitting, closing,
//! zooming, resizing), its Claude keys (M-a to what needs you, M-A to the
//! next idle tab, M-c to the tab's Claude, M-y to copy its latest reply,
//! M-f to pin a tab), M-h for the tab's history (new,
//! src/history), M-s into the sidebar, M-S to turn it on or off, and the views'
//! (M-v, M-i, M-r, M-l, M-S-f, M-u, src/views), M-d (src/diff) and Notes'
//! M-N and M-e (src/notes/serve.rs), C-w, M-R and M-O (src/extras), under the
//! same keys, with the prefix `M-b` for the rest;
//! `~/.config/switchboard/keys.json` adds to or changes them:
//!
//! ```json
//! { "root": { "M-z": "new-tab", "M-w": null }, "prefix": { "y": "copy-mode" } }
//! ```
//!
//! A binding names an action, as docs/guide.md lists them, or `null` to
//! unbind. Each action is one of `Action`'s, written as it is parsed by
//! `Action::parse`.
//!
//! Each action has a description and tags (`Action::note`), as tmux.conf
//! gave every binding one with `bind -N "Split pane to the left #panes
//! #split"`: the M-p palette (src/ui/palette.rs) lists every action by it,
//! with its keys, and the actions no key is bound to by default
//! (`Action::palette_only`) with none.

use std::collections::{HashMap, HashSet};

use serde_json::Value;

use switchboard_plugin_api::PaletteCommand;

use super::input::Key;
use super::{Direction, part};

/// What a key does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Move to the pane in a direction.
    SelectPane(Direction),
    /// The previous or next tab, wrapping round.
    PrevTab,
    NextTab,
    /// The tab you were on before.
    LastTab,
    /// Back or forward through the tabs visited, as a browser's buttons.
    TabBack,
    TabForward,
    /// The tab with this number (1-based, as the header shows).
    SelectTab(usize),
    /// A new tab, its shell in the current pane's directory.
    NewTab,
    /// A new pane on that side of the current one, in its directory.
    Split(Direction),
    /// Close the current pane (its tab, when it is the last).
    ClosePane,
    /// M-w: the current pane, or the tab from its Claude pane or its one
    /// pane.
    CloseHere,
    /// Close the current tab, after asking (tmux's prefix `&`).
    CloseTab,
    /// The next pane of the tab, going round (tmux's prefix `o`).
    NextPane,
    /// The pane you were in before, in this tab (tmux's prefix `;`).
    LastPane,
    /// Zoom the current pane to the whole tab, or back.
    Zoom,
    /// Grow the current pane toward a direction by cells.
    Resize(Direction, u16),
    /// Leave the workspace running and end this client.
    Detach,
    /// Scroll back through the pane's history, with vi keys.
    CopyMode,
    /// The prefix key itself, sent to the pane.
    SendPrefix,
    /// Every binding, in a list.
    ListKeys,
    /// The next tab that needs you: waiting, then done, then flagged.
    NextNeedsYou,
    /// The next idle tab, in the sidebar's Idle order (M-A).
    NextIdle,
    /// Into the pane running Claude in this tab.
    FocusClaude,
    /// The latest reply of this tab's Claude, copied (M-y).
    CopyReply,
    /// A page back or forward through the conversation of the Claude in
    /// front, sent to it as PageUp or PageDown, since its fullscreen view
    /// keeps no history for copy mode (C-M-u, C-M-d); in any other pane the
    /// key goes on to the pane's program.
    ClaudePageUp,
    ClaudePageDown,
    /// The tab's history: a timeline of its Claude session under its
    /// conversation at the moment chosen (M-h, src/history).
    History,
    /// Flag the tab, filing it under Flagged, or unflag it.
    TogglePin,
    /// The palette: every command, to find and run one (M-p).
    Palette,
    /// Show every tip again, each once more.
    ResetTips,
    /// Choose the first picture shown beside the pane (`switchboard look`),
    /// giving the pictures the keys, as a click on one does.
    ChoosePicture,
    /// Switch between the light and dark theme (the theme setting;
    /// crates/ui/src/theme.rs).
    ToggleTheme,
    /// Into the sidebar, or back out of it (M-s).
    FocusSidebar,
    /// Turn the sidebar on or off (the sidebar setting).
    ToggleSidebar,
    /// Show the coordinator's conversation beside the tab in front, or
    /// hide it (M-C; src/coordinator).
    #[cfg(feature = "coordinator")]
    Coordinator,
    /// A new tab running Claude, in a directory picked from the ones you
    /// work in (M-t, M-n; src/work/serve.rs).
    NewClaudeTab,
    /// Work on a repository's tickets, issues or a note's items, each in a
    /// new tab running `wt` (M-W).
    WorkOnTickets,
    /// Work on a branch, new or existing, in a new tab running `wtb` (M-B).
    WorkOnBranch,
    /// Work on a task typed in, in a new tab running `wtb --prompt`, on a
    /// branch named after it.
    WorkOnTask,
    /// Work on a pull request in a new tab running `wtpr`.
    WorkOnPr,
    /// Review a contributor's open PR in a new tab in the main clone running
    /// `/review-pr <number>`, listed only in a repository with that project
    /// skill (src/work/serve.rs).
    ReviewPr,
    /// Try the tab's worktree: `switchboard try` in a new background tab,
    /// attaching the try's workspace there once it's built (src/work/try_tab.rs).
    TryBranch,
    /// Work on a note's checklist items, each in a new tab running `wt` (M-I).
    WorkOnNote,
    /// Work on one of a repository's open GitHub issues in a new tab running
    /// `wt --issue` (src/work/serve.rs).
    WorkOnIssue,
    /// Carry on shaping Linear tickets, each in a new tab running `shape`.
    ContinueShaping,
    /// Shape a note's checklist items as Linear tickets, each in a new tab
    /// (note-shape.sh; src/work/shape_note.rs).
    ShapeNote,
    /// Shape a new ticket from an idea typed in (note-shape.sh's
    /// `prompt`).
    ShapeNewTicket,
    /// The branch's PR description as GitHub draws it, as images in place
    /// of the pane (pr-image.js; src/views/image).
    PrImage,
    /// The branch's Linear ticket drawn the same way.
    TicketImage,
    /// Mission control, or closed when it is open (M-Space; src/mission).
    MissionControl,
    /// The Work map as a picker of the open tabs (M-j).
    FindTab,
    /// The Reopen view as a picker: tabs closed and past Claude sessions
    /// (M-o).
    ReviveWorktree,
    /// Mission control's Settings view.
    Settings,
    /// A reminder on the current tab (remind.sh).
    RemindTab,
    /// The current tab's status set by hand, until Switchboard's own
    /// reading of it changes (`@tab_status`).
    TabStatus,
    /// A picker of the other tabs, the one chosen one the current tab
    /// waits on (`@tab_waits_on`, src/sidebar/serve/waits.rs).
    TabWaitOn,
    /// A picker of the open tabs' numbers and the next free one: the one
    /// chosen becomes the current tab's, swapping with the tab that had it
    /// (src/tabs/numbers.rs).
    TabNumber,
    /// The current tab's number pinned, kept from new tabs while it is
    /// closed (`@tab_number_pinned`), or unpinned.
    PinTabNumber,
    UnpinTabNumber,
    /// The tab's whole title in a box, which the sidebar and the status
    /// line cut (M-T; tab-title.sh; src/tabs/title.rs).
    TabTitle,
    /// A picker of the PRs the tab follows, which makes the one chosen its
    /// current PR, for M-v, M-d and its label (src/tabs/prs.rs).
    TabPrs,
    /// The tab closed most recently opened again, as a browser's
    /// Cmd-Shift-T does (M-T; src/usage/serve.rs's `reopen_last`).
    ReopenLastTab,
    /// A part's command, by its name: the views', the diff's, Notes', the
    /// extras' and the rest, each declared in its part's manifest
    /// (src/mux/part/).
    Part(String),
    /// Build the checkout a build from a clone came from, then restart the
    /// server on it when it is new, keeping every pane, tab and terminal
    /// attached (src/mux/latest.rs, src/mux/upgrade.rs).
    Upgrade,
    /// The restart's steps box taken off the screen, the build going on
    /// (src/mux/build_row.rs).
    HideBuildRow,
    /// The tabs from before the last start brought back beside the
    /// workspace's one tab (src/mux/persist.rs's `restore_layout`).
    RestoreLayout,
    /// The computer kept awake whatever runs, until pressed again
    /// (src/awake).
    KeepAwake,
    /// The menu a right click would open, for what is chosen: the
    /// sidebar's row, mission control's item (S-F10).
    ContextMenu,
}

/// The palette command a part declares under `name`, and what the name adds
/// to its family's, for one made at run time.
fn declared(name: &str) -> Option<(&'static PaletteCommand, &str)> {
    let (_, command) = part::command(name)?;
    let rest = match command.name.ends_with(':') {
        true => &name[command.name.len()..],
        false => "",
    };
    Some((command, rest))
}

impl Action {
    /// A part's command, by its name.
    pub fn part(name: &str) -> Action {
        Action::Part(name.to_string())
    }

    /// An action from its name in keys.json: `select-pane-left`,
    /// `prev-tab`, `next-tab`, `last-tab`, `select-tab-3`, `new-tab`,
    /// `split-right`, `close-pane`, `zoom`, `resize-left-5`, `detach`,
    /// `copy-mode`, `send-prefix`, `list-keys`, `next-needs-you`,
    /// `next-idle`, `focus-claude`, `copy-reply`, `claude-page-up`,
    /// `claude-page-down`, `toggle-pin`, `palette`,
    /// `choose-picture`,
    /// `reset-tips`, `toggle-theme`, `focus-sidebar`, `toggle-sidebar`,
    /// `new-claude-tab`,
    /// `work-on-tickets`, `work-on-branch`, `work-on-pr`, `work-on-note`,
    /// `continue-shaping`, `shape-note`, `shape-new-ticket`, `pr-image`,
    /// `ticket-image`, `mission-control`, `find-tab`,
    /// `revive-worktree`, `settings`, `remind-tab`, `tab-title`,
    /// `reopen-last-tab`, `upgrade`, and every part's commands, by the
    /// names their manifests declare (a former one read as the command it
    /// names now).
    pub fn parse(name: &str) -> Option<Action> {
        let dir = |d: &str| match d {
            "left" => Some(Direction::Left),
            "right" => Some(Direction::Right),
            "up" => Some(Direction::Up),
            "down" => Some(Direction::Down),
            _ => None,
        };
        if let Some((command, rest)) = declared(name) {
            return Some(Action::Part(command.name.clone() + rest));
        }
        Some(match name {
            "prev-tab" => Action::PrevTab,
            "next-tab" => Action::NextTab,
            "last-tab" => Action::LastTab,
            "tab-back" => Action::TabBack,
            "tab-forward" => Action::TabForward,
            "new-tab" => Action::NewTab,
            "close-pane" => Action::ClosePane,
            "close-here" => Action::CloseHere,
            "close-tab" => Action::CloseTab,
            "next-pane" => Action::NextPane,
            "last-pane" => Action::LastPane,
            "zoom" => Action::Zoom,
            "detach" => Action::Detach,
            "copy-mode" => Action::CopyMode,
            "send-prefix" => Action::SendPrefix,
            "list-keys" => Action::ListKeys,
            "next-needs-you" => Action::NextNeedsYou,
            "next-idle" => Action::NextIdle,
            "focus-claude" => Action::FocusClaude,
            "copy-reply" => Action::CopyReply,
            "claude-page-up" => Action::ClaudePageUp,
            "claude-page-down" => Action::ClaudePageDown,
            "history" => Action::History,
            "toggle-pin" => Action::TogglePin,
            "palette" => Action::Palette,
            "reset-tips" => Action::ResetTips,
            "choose-picture" => Action::ChoosePicture,
            "toggle-theme" => Action::ToggleTheme,
            "focus-sidebar" => Action::FocusSidebar,
            "toggle-sidebar" => Action::ToggleSidebar,
            #[cfg(feature = "coordinator")]
            "coordinator" => Action::Coordinator,
            "new-claude-tab" => Action::NewClaudeTab,
            "work-on-tickets" => Action::WorkOnTickets,
            "work-on-branch" => Action::WorkOnBranch,
            "work-on-task" => Action::WorkOnTask,
            "work-on-pr" => Action::WorkOnPr,
            "review-pr" => Action::ReviewPr,
            "try-branch" => Action::TryBranch,
            "work-on-note" => Action::WorkOnNote,
            "work-on-issue" => Action::WorkOnIssue,
            "continue-shaping" => Action::ContinueShaping,
            "shape-note" => Action::ShapeNote,
            "shape-new-ticket" => Action::ShapeNewTicket,
            "pr-image" => Action::PrImage,
            "ticket-image" => Action::TicketImage,
            "mission-control" => Action::MissionControl,
            "find-tab" => Action::FindTab,
            "revive-worktree" => Action::ReviveWorktree,
            "settings" => Action::Settings,
            "remind-tab" => Action::RemindTab,
            "tab-status" => Action::TabStatus,
            "tab-wait-on" => Action::TabWaitOn,
            "tab-number" => Action::TabNumber,
            "pin-tab-number" => Action::PinTabNumber,
            "unpin-tab-number" => Action::UnpinTabNumber,
            "tab-title" => Action::TabTitle,
            "tab-prs" => Action::TabPrs,
            "reopen-last-tab" => Action::ReopenLastTab,
            "upgrade" => Action::Upgrade,
            "hide-build-row" => Action::HideBuildRow,
            "restore-layout" => Action::RestoreLayout,
            "keep-awake" => Action::KeepAwake,
            "context-menu" => Action::ContextMenu,
            _ => {
                if let Some(d) = name.strip_prefix("select-pane-") {
                    Action::SelectPane(dir(d)?)
                } else if let Some(d) = name.strip_prefix("split-") {
                    Action::Split(dir(d)?)
                } else if let Some(n) = name.strip_prefix("select-tab-") {
                    Action::SelectTab(n.parse().ok().filter(|n| *n > 0)?)
                } else {
                    let rest = name.strip_prefix("resize-")?;
                    let (d, cells) = rest.split_once('-').unwrap_or((rest, "5"));
                    Action::Resize(dir(d)?, cells.parse().ok()?)
                }
            }
        })
    }

    /// The action's name, as `parse` reads it.
    pub fn name(&self) -> String {
        let dir = |d: &Direction| match d {
            Direction::Left => "left",
            Direction::Right => "right",
            Direction::Up => "up",
            Direction::Down => "down",
        };
        match self {
            Action::SelectPane(d) => format!("select-pane-{}", dir(d)),
            Action::PrevTab => "prev-tab".into(),
            Action::NextTab => "next-tab".into(),
            Action::LastTab => "last-tab".into(),
            Action::TabBack => "tab-back".into(),
            Action::TabForward => "tab-forward".into(),
            Action::SelectTab(n) => format!("select-tab-{n}"),
            Action::NewTab => "new-tab".into(),
            Action::Split(d) => format!("split-{}", dir(d)),
            Action::ClosePane => "close-pane".into(),
            Action::CloseHere => "close-here".into(),
            Action::CloseTab => "close-tab".into(),
            Action::NextPane => "next-pane".into(),
            Action::LastPane => "last-pane".into(),
            Action::Zoom => "zoom".into(),
            Action::Resize(d, n) => format!("resize-{}-{n}", dir(d)),
            Action::Detach => "detach".into(),
            Action::CopyMode => "copy-mode".into(),
            Action::SendPrefix => "send-prefix".into(),
            Action::ListKeys => "list-keys".into(),
            Action::NextNeedsYou => "next-needs-you".into(),
            Action::NextIdle => "next-idle".into(),
            Action::FocusClaude => "focus-claude".into(),
            Action::CopyReply => "copy-reply".into(),
            Action::ClaudePageUp => "claude-page-up".into(),
            Action::ClaudePageDown => "claude-page-down".into(),
            Action::History => "history".into(),
            Action::TogglePin => "toggle-pin".into(),
            Action::Palette => "palette".into(),
            Action::ResetTips => "reset-tips".into(),
            Action::ChoosePicture => "choose-picture".into(),
            Action::ToggleTheme => "toggle-theme".into(),
            Action::FocusSidebar => "focus-sidebar".into(),
            Action::ToggleSidebar => "toggle-sidebar".into(),
            #[cfg(feature = "coordinator")]
            Action::Coordinator => "coordinator".into(),
            Action::NewClaudeTab => "new-claude-tab".into(),
            Action::WorkOnTickets => "work-on-tickets".into(),
            Action::WorkOnBranch => "work-on-branch".into(),
            Action::WorkOnTask => "work-on-task".into(),
            Action::WorkOnPr => "work-on-pr".into(),
            Action::ReviewPr => "review-pr".into(),
            Action::TryBranch => "try-branch".into(),
            Action::WorkOnNote => "work-on-note".into(),
            Action::WorkOnIssue => "work-on-issue".into(),
            Action::ContinueShaping => "continue-shaping".into(),
            Action::ShapeNote => "shape-note".into(),
            Action::ShapeNewTicket => "shape-new-ticket".into(),
            Action::PrImage => "pr-image".into(),
            Action::TicketImage => "ticket-image".into(),
            Action::MissionControl => "mission-control".into(),
            Action::FindTab => "find-tab".into(),
            Action::ReviveWorktree => "revive-worktree".into(),
            Action::Settings => "settings".into(),
            Action::RemindTab => "remind-tab".into(),
            Action::TabStatus => "tab-status".into(),
            Action::TabWaitOn => "tab-wait-on".into(),
            Action::TabNumber => "tab-number".into(),
            Action::PinTabNumber => "pin-tab-number".into(),
            Action::UnpinTabNumber => "unpin-tab-number".into(),
            Action::TabTitle => "tab-title".into(),
            Action::TabPrs => "tab-prs".into(),
            Action::ReopenLastTab => "reopen-last-tab".into(),
            Action::Part(name) => name.clone(),
            Action::Upgrade => "upgrade".into(),
            Action::HideBuildRow => "hide-build-row".into(),
            Action::RestoreLayout => "restore-layout".into(),
            Action::KeepAwake => "keep-awake".into(),
            Action::ContextMenu => "context-menu".into(),
        }
    }

    /// What it does, in words, for the list of keys: tmux.conf's
    /// descriptions without their tags.
    pub fn about(&self) -> String {
        let side = |d: &Direction| match d {
            Direction::Left => "to the left",
            Direction::Right => "to the right",
            Direction::Up => "above",
            Direction::Down => "below",
        };
        let toward = |d: &Direction| match d {
            Direction::Left => "left",
            Direction::Right => "right",
            Direction::Up => "up",
            Direction::Down => "down",
        };
        match self {
            Action::SelectPane(Direction::Left) => "Move to the pane on the left (as C-w h)".into(),
            Action::SelectPane(Direction::Right) => {
                "Move to the pane on the right (as C-w l)".into()
            }
            Action::SelectPane(Direction::Up) => "Move to the pane above (as C-w k)".into(),
            Action::SelectPane(Direction::Down) => "Move to the pane below (as C-w j)".into(),
            Action::PrevTab => "Previous tab".into(),
            Action::NextTab => "Next tab".into(),
            Action::LastTab => "Go back to the previous tab or view".into(),
            Action::TabBack => "Back to the tab or view before".into(),
            Action::TabForward => "Forward to the tab or view after".into(),
            Action::SelectTab(n) => format!("Go to tab {n}"),
            Action::NewTab => "New tab".into(),
            Action::Split(d) => format!("Split pane {}", side(d)),
            Action::ClosePane => "Close the pane".into(),
            Action::CloseHere => "Close the pane, or the tab from its Claude pane or its one pane".into(),
            Action::CloseTab => "Close the tab, after asking".into(),
            Action::NextPane => "Move to the next pane in the tab".into(),
            Action::LastPane => "Go back to the pane you were in before".into(),
            Action::Zoom => "Zoom the pane in or out".into(),
            Action::Resize(d, 5) => format!("Move the pane's divider {}", toward(d)),
            Action::Resize(d, n) => format!("Move the pane's divider {} by {n}", toward(d)),
            Action::Detach => "Detach, leaving everything running".into(),
            Action::CopyMode => "Copy mode: scroll back through the pane's history, select and copy with the keyboard".into(),
            Action::SendPrefix => "Send the prefix key to the pane".into(),
            Action::ListKeys => "List the keys".into(),
            Action::NextNeedsYou => "Go to the next tab that needs you".into(),
            Action::NextIdle => "Go to the next idle tab".into(),
            Action::FocusClaude => {
                "Jump to the pane running Claude in this tab, pasting what the diff's cursor is on while the diff is in front".into()
            }
            Action::CopyReply => "Copy the latest reply of this tab's Claude".into(),
            Action::ClaudePageUp => {
                "Scroll Claude's conversation back a page, in a pane running Claude (elsewhere the key goes on to the pane)".into()
            }
            Action::ClaudePageDown => {
                "Scroll Claude's conversation forward a page, in a pane running Claude (elsewhere the key goes on to the pane)".into()
            }
            Action::History => {
                "Show this tab's history: its Claude session on a timeline, under its conversation then"
                    .into()
            }
            Action::TogglePin => "Flag or unflag this tab, filing it under Flagged".into(),
            Action::Palette => "Find a command and run it (the palette)".into(),
            Action::ResetTips => "Show the tips again, each once more".into(),
            Action::ChoosePicture => "Show this tab's pictures and move into them".into(),
            Action::ToggleTheme => "Toggle light and dark theme".into(),
            Action::FocusSidebar => "Jump into the sidebar, or back out of it".into(),
            Action::ToggleSidebar => "Turn the sidebar on or off".into(),
            #[cfg(feature = "coordinator")]
            Action::Coordinator => "Talk to the coordinator".into(),
            Action::NewClaudeTab => "New tab, running Claude, in a directory you pick".into(),
            Action::WorkOnTickets => "Start work on tickets in new tabs (wt)".into(),
            Action::WorkOnBranch => {
                "Start work on a branch, new or existing, in a new tab (wtb)".into()
            }
            Action::WorkOnTask => {
                "Start work on a task you type, in a new tab on a branch named after it (wtb --prompt)"
                    .into()
            }
            Action::WorkOnPr => "Start work on a PR in a new tab (wtpr)".into(),
            Action::ReviewPr => "Review a contributor's PR in a new tab (/review-pr)".into(),
            Action::TryBranch => "Try this tab's branch".into(),
            Action::WorkOnNote => "Start work on a note's checklist items in new tabs (wt)".into(),
            Action::WorkOnIssue => "Start work on a GitHub issue in a new tab (wt --issue)".into(),
            Action::ContinueShaping => "Continue shaping Linear tickets, each in a new tab".into(),
            Action::ShapeNote => "Shape a note's checklist items as Linear tickets".into(),
            Action::ShapeNewTicket => {
                "Shape a new ticket from what you type, in a new tab".into()
            }
            Action::PrImage => {
                "View the branch's PR description as an image, as GitHub draws it, in place of this pane".into()
            }
            Action::TicketImage => {
                "View the branch's Linear ticket as an image, as the PR image shows a PR, in place of this pane".into()
            }
            Action::MissionControl => "Open or close mission control".into(),
            Action::FindTab => "Search and jump to a tab".into(),
            Action::ReviveWorktree => {
                "Reopen a closed tab or resume a past Claude session".into()
            }
            Action::Settings => "Settings: turn the workspace's options on and off".into(),
            Action::RemindTab => {
                "Remind me about this tab later, as Slack does: it waits under Reminders with the time left, then needs you".into()
            }
            Action::TabStatus => "Set this tab's status…".into(),
            Action::TabWaitOn => "Make this tab wait on another…".into(),
            Action::TabNumber => "Move this tab to number…".into(),
            Action::PinTabNumber => "Pin this tab's number".into(),
            Action::UnpinTabNumber => "Unpin this tab's number".into(),
            Action::TabTitle => "Show this tab's full title".into(),
            Action::TabPrs => "Show another of this tab's PRs".into(),
            Action::ReopenLastTab => "Reopen the most recently closed tab".into(),
            Action::Part(name) => declared(name)
                .map(|(c, rest)| c.about.replace("{}", rest))
                .unwrap_or_default(),
            Action::Upgrade => "Restart Switchboard on the latest main".into(),
            Action::HideBuildRow => "Hide the restart's progress".into(),
            Action::RestoreLayout => "Restore the layout from before the last start".into(),
            Action::KeepAwake => {
                "Keep the computer awake until I say, or back to only while tabs work".into()
            }
            Action::ContextMenu => {
                "Open the menu a right click would, for what is chosen: the sidebar's row, mission control's item".into()
            }
        }
    }

    /// More on what it does than `about`, for the palette's preview of the
    /// chosen command.
    pub fn detail(&self) -> String {
        match self {
            Action::SelectPane(_) => {
                "Past the edge it comes round to the far side; from the leftmost pane it goes into the sidebar. In the diff and Notes it moves between the app's own windows first.".into()
            }
            Action::PrevTab | Action::NextTab => {
                "Tabs go in their session's order, the one they opened in (a moved tab in its new place), coming round past either end.".into()
            }
            Action::TabBack | Action::TabForward => {
                "Through the tabs you visited, as a browser's back and forward do; with nothing that way it does nothing.".into()
            }
            Action::LastTab => {
                "Pressed again, it goes back the other way, so two tabs can be swapped between with one key.".into()
            }
            Action::SelectTab(_) => {
                "M-1 to M-9 go to the tab with that number, the one the header and the sidebar show, in whichever session it is; a tab keeps its number while it is open, so with no tab numbered that, nothing happens. For a tab past 9, digits typed right after it finish the number (M-1 then 6 for tab 16), within Settings' tab_digit_delay; with no open tab whose number could grow from it, it goes at once.".into()
            }
            Action::NewTab => {
                "The tab runs your shell in the current pane's directory and goes right after the current one.".into()
            }
            Action::Split(_) => {
                "The new pane runs your shell in the current pane's directory and takes the focus.".into()
            }
            Action::ClosePane => {
                "It asks first when a program other than a shell at its prompt runs in it (Settings' confirm_close). The last pane closes its tab.".into()
            }
            Action::CloseHere => {
                "In the tab's Claude pane, in a tab's one pane, or on its sidebar row, it asks to close the tab; anywhere else it closes only the pane, asking first when a program runs in it (Settings' confirm_close).".into()
            }
            Action::CloseTab => {
                "The question names the programs running in its panes. Closing it ends them.".into()
            }
            Action::NextPane => {
                "Past the last pane it comes round to the first.".into()
            }
            Action::LastPane => {
                "Pressed again, it goes back, so two panes can be swapped between with one key.".into()
            }
            Action::Zoom => {
                "The pane covers the tab, the sidebar too, until zoomed out again; the others keep running behind it.".into()
            }
            Action::Resize(..) => {
                "The pane's divider on that side moves that way, growing the pane; with none there, its divider on the other side does, shrinking it. Resizing the terminal keeps each pane's share.".into()
            }
            Action::Detach => {
                "This terminal leaves the workspace, and every pane's program goes on running. Run switchboard again to attach.".into()
            }
            Action::CopyMode => {
                "Vim's keys move through the 10,000 lines each pane keeps, v selects and y copies to the clipboard; q leaves it.".into()
            }
            Action::SendPrefix => {
                "The program in the pane gets M-b itself, for one that has a use for it.".into()
            }
            Action::ListKeys => {
                "Every key bound now, yours from keys.json included, in a box j and k scroll. M-/ shows them with every part's keys in mission control.".into()
            }
            Action::NextNeedsYou => {
                "Reminders come due go first, then the tabs waiting on you, then the finished, then the flagged ones, then the Build failing tabs, then a filtered sidebar's Reminders elsewhere, then the notifications. Pressed again, it walks on, coming round.".into()
            }
            Action::NextIdle => {
                "Pressed again, it walks on through the idle tabs of every session, coming round. A tab with no Claude isn't on the list.".into()
            }
            Action::FocusClaude => {
                "From any pane of the tab, or the sidebar. It says so when the tab has no Claude. With the diff in front, a reference to what its cursor is on (the file and line as an @ mention, the definition and name there, the story's chapter) is pasted into Claude's prompt first, unsent, at its cursor and on a line of its own after a draft, while Claude is at its prompt; a diff in Claude's place closes.".into()
            }
            Action::CopyReply => {
                "The last message Claude wrote text in, from its session's transcript, onto the clipboard; a box says how many lines, or that there is no reply yet.".into()
            }
            Action::ClaudePageUp | Action::ClaudePageDown => {
                "Claude Code's fullscreen view keeps no history for copy mode, so this sends it PageUp or PageDown, as fn+↑ and fn+↓ do, which scroll its conversation itself. In a pane not running Claude the key goes on to the pane's program unchanged, and C-u and C-d stay the prompt's in Claude's Vim mode.".into()
            }
            Action::History => {
                "A timeline of the session's state, your turns, commits, review rounds and context under its conversation at the moment shown; h/l move through time, [ ] go by turns, c to a commit, w to a wait, s shows the screen as it was, / searches the turns (n N to the matches), { } go to the tab's earlier sessions, Esc back to now.".into()
            }
            Action::TogglePin => {
                "A flagged tab stays under Flagged, below Needs you, whatever its Claude is doing, until unflagged; going to it doesn't clear it.".into()
            }
            Action::Palette => {
                "Type to narrow by what a command does or its tags; Enter runs it in the pane you were in.".into()
            }
            Action::ResetTips => {
                "Each tip comes back once more, in the top-right corner, the next time what it teaches would help.".into()
            }
            Action::ChoosePicture => {
                "With none beside the pane, the pictures switchboard look showed in this tab come back, newest first, the newest chosen, in place of what the side panel shows; with them up, the first is chosen, as a click on one does. Either way the pictures take the keys: j and k move the choice, Enter opens its menu, h, Esc or M-g again give the keys back. With none kept, or no room beside the pane, it says so.".into()
            }
            Action::ToggleTheme => {
                "Sets the theme setting to the other one. The programs in your panes keep your terminal's own colors.".into()
            }
            Action::FocusSidebar => {
                "In the sidebar, the arrows or j and k move between tabs and Enter goes to one; pressed again, the focus goes back to the pane.".into()
            }
            Action::ToggleSidebar => {
                "Flips Settings' sidebar setting, for every tab. A terminal narrower than 90 columns has none either way.".into()
            }
            #[cfg(feature = "coordinator")]
            Action::Coordinator => {
                "Its conversation beside the tab in front, in the side panel where there is room and over the tab's right half where there isn't, with the keys; Escape gives the keys back to the tab and pressed again it hides. Off in Settings (coordinator), it says so.".into()
            }
            Action::NewClaudeTab => {
                "The directories picked before come first, then the one you're in. Claude starts from your shell, which stays in the tab when it exits; then you may name the tab.".into()
            }
            Action::WorkOnTickets => {
                "With Linear tickets on the clipboard, asks for those, then the repository, the ones keeping their work in Linear first; else the repository, then lists its open work from where it keeps it: your Linear tickets, its GitHub issues, or a note's items. Each gets a worktree and a tab running wt on it.".into()
            }
            Action::WorkOnBranch => {
                "Lists the repository's branches, the most recently committed first; a name no branch matches makes a new one. The tab runs Claude in a worktree on it.".into()
            }
            Action::WorkOnTask => {
                "Asks for the repository, then what to do. A new branch named after it is made off the default branch, and the tab runs Claude in a worktree on it, starting with what you typed.".into()
            }
            Action::WorkOnPr => {
                "Asks for the PR's number or link. Claude reads the PR and says where it stands, changing nothing until you say; a fork's PR opens untrusted, running none of its code.".into()
            }
            Action::TryBranch => {
                "Builds the tab's worktree with switchboard try in a new tab in the background, its build shown there, then attaches the try's workspace in that tab, under a home of its own. Someone else's code is refused, as try refuses it.".into()
            }
            Action::ReviewPr => {
                "Lists the repository's open PRs from forks; the tab runs Claude in the main clone, reviewing without running the PR's code outside the sealed try.".into()
            }
            Action::WorkOnNote => {
                "Asks for the repository, the note and its unticked items, then where to land; parked sections and items already under way are left out.".into()
            }
            Action::WorkOnIssue => {
                "Asks for the repository, then lists its open issues, the ones assigned to you first, the newest first; a number typed is taken too. The tab runs Claude in a worktree on the issue's branch.".into()
            }
            Action::ContinueShaping => {
                "Asks for the tickets, then a directory in a repository, and runs shape --continue in a tab for each.".into()
            }
            Action::ShapeNote => {
                "Picks a note, its items and a repository, then opens a background tab running /shape for each item. The items go to Claude only once you choose them.".into()
            }
            Action::ShapeNewTicket => {
                "The idea typed goes to a background tab running /shape in the repository you pick, filed where its tickets are kept; Linear ticket IDs typed alone are shaped further in Linear.".into()
            }
            Action::PrImage => {
                "Chrome draws its HTML with GitHub's stylesheet and Mermaid diagrams, shown a page at a time; j, k and Space page, q closes it.".into()
            }
            Action::TicketImage => {
                "Drawn as the PR image draws a PR, a page at a time; j, k and Space page, q closes it.".into()
            }
            Action::MissionControl => {
                "Every tab of every session as a card, then the views (Reopen, PRs, CI, tickets, your day, Settings) named in the bar across the top.".into()
            }
            Action::FindTab => {
                "The Work map with the open tabs alone, a filter already typing, which finds a tab by its name or by what its panes show (Search what panes show), its matching lines under its row; Enter opens the chosen tab's menu, so Enter twice goes to it, and Go to the match there scrolls its pane back to the match.".into()
            }
            Action::ReviveWorktree => {
                "The Reopen view as a picker: closed tabs, past Claude sessions and the worktrees no tab has open; Enter opens the chosen row's menu, its first option reopening or resuming it. Untrusted worktrees are left out.".into()
            }
            Action::Settings => {
                "Mission control's Settings view: every option by category, then your own files' settings. What you change is kept in ~/.config/switchboard/settings.json.".into()
            }
            Action::RemindTab => {
                "Asks when (20 minutes to next Monday, or a time typed like 45m or 3pm) and what for. Until then the tab waits under Reminders.".into()
            }
            Action::TabStatus => {
                "Files the tab under the sidebar's group you choose, marked set by you, until Switchboard's own reading of it changes; Let Switchboard decide gives it back at once. A pin and a reminder still win.".into()
            }
            Action::TabNumber => {
                "Each open tab's number and name, then the next free number: another tab's swaps the two tabs' numbers, a free one moves the tab there. M-<n> goes to the tab numbered n.".into()
            }
            Action::PinTabNumber => {
                "While the tab is closed, no new tab takes its number, and reopening it from the Reopen view gives it back. The pin goes with the tab when it moves; the sidebar and M-j mark its number with a dim ·.".into()
            }
            Action::UnpinTabNumber => {
                "Its number is a number like any other again: once it closes, a new tab may take it.".into()
            }
            Action::TabWaitOn => {
                "Files the tab under Waiting on a tab, its row naming the tab chosen, until that tab's PR (the one it follows now, else its first) merges or the tab closes; a message says when it can go on. A tab waiting on you stays under Needs you. Settings' \"Let a tab wait on another\" (tab_waits_on).".into()
            }
            Action::TabPrs => {
                "Every PR the tab's Claude opened or looked at, and its branch's, each with its repository, title and where it stands; Enter makes the one chosen current, which its label leads with and M-v and M-d open.".into()
            }
            Action::TabTitle => {
                "The title wrapped, its PR number in front, then its branch, directory, PR and ticket as far as the workspace knows them; y copies the title.".into()
            }
            Action::ReopenLastTab => {
                "In its directory, with its name and its Claude resumed, as the Reopen view reopens one; pressed again, the one closed before.".into()
            }
            Action::Part(name) => declared(name)
                .map(|(c, rest)| c.detail.replace("{}", rest))
                .unwrap_or_default(),
            Action::Upgrade => {
                "Builds the checkout the running binary came from, then the server runs the new build in its own process, handing it every pane, so nothing in a pane ends.".into()
            }
            Action::HideBuildRow => {
                "Closes the box of the restart's steps; the build goes on, the sidebar's row still shows it, and its result is said when it ends. M-Esc closes it too while it shows.".into()
            }
            Action::RestoreLayout => {
                "For when the tabs didn't come back after a restart: the tabs kept from before the server last started (layout.json.start) open beside the one tab you have, each Claude resumed. It refuses while other tabs are open.".into()
            }
            Action::KeepAwake => {
                "Held whatever the tabs do, through a restart on a new build too, until chosen again, which goes back to Settings' \"Keep the computer awake while tabs work\" (keep_awake). A ☕ shows while it holds; the display still sleeps.".into()
            }
            Action::ContextMenu => {
                "The context-menu key of desktops and browsers. In the sidebar it opens the chosen row's menu, as m there does; in mission control the chosen item's, as Enter does, or the view's, as m does; in a pane the key goes on to the pane's program.".into()
            }
        }
    }

    /// What it is about, as tmux.conf's `#tags`: matched in the palette as
    /// any other word, and shown dimmed.
    pub fn tags(&self) -> Vec<&'static str> {
        let tags: &[&str] = match self {
            Action::Part(name) => {
                return declared(name)
                    .map(|(c, _)| c.tags.iter().map(String::as_str).collect())
                    .unwrap_or_default();
            }
            Action::SelectPane(_) => &["panes", "navigate"],
            Action::PrevTab
            | Action::NextTab
            | Action::LastTab
            | Action::TabBack
            | Action::TabForward
            | Action::SelectTab(_) => &["tabs", "navigate"],
            Action::NewTab => &["tabs", "new"],
            Action::Split(_) => &["panes", "split"],
            Action::ClosePane => &["panes", "close"],
            Action::CloseHere => &["panes", "tabs", "close"],
            Action::CloseTab => &["tabs", "close"],
            Action::NextPane | Action::LastPane => &["panes", "navigate"],
            Action::Zoom => &["panes", "layout"],
            Action::Resize(..) => &["panes", "resize"],
            Action::Detach => &["session", "detach"],
            Action::CopyMode => &["panes", "scroll", "history"],
            Action::SendPrefix => &["keys"],
            Action::ListKeys => &["help", "keys"],
            Action::NextNeedsYou | Action::NextIdle | Action::FocusClaude => {
                &["claude", "tabs", "navigate"]
            }
            Action::CopyReply => &["claude", "copy"],
            Action::ClaudePageUp | Action::ClaudePageDown => &["claude", "panes", "scroll"],
            Action::History => &["claude", "tabs", "history"],
            Action::TogglePin => &["tabs", "pin"],
            Action::Palette => &["palette"],
            Action::ResetTips => &["help", "tips"],
            Action::ChoosePicture => &["pictures", "look", "tabs"],
            Action::ToggleTheme => &["theme", "colors"],
            Action::FocusSidebar => &["sidebar", "tabs", "navigate"],
            Action::ToggleSidebar => &["sidebar"],
            #[cfg(feature = "coordinator")]
            Action::Coordinator => &["tabs", "claude", "coordinator"],
            Action::NewClaudeTab => &["tabs", "claude", "new"],
            Action::WorkOnTickets => &["ticket", "issue", "notes", "worktree", "new"],
            Action::WorkOnBranch => &["git", "branch", "worktree", "new"],
            Action::WorkOnTask => &["git", "branch", "worktree", "new"],
            Action::WorkOnPr => &["github", "pr", "worktree", "new"],
            Action::ReviewPr => &["github", "pr", "review"],
            Action::TryBranch => &["tabs", "switchboard", "try", "build"],
            Action::WorkOnNote => &["notes", "worktree", "new"],
            Action::WorkOnIssue => &["github", "issue", "worktree", "new"],
            Action::ContinueShaping => &["linear", "ticket", "shape"],
            Action::ShapeNote => &["notes", "linear", "shape"],
            Action::ShapeNewTicket => &["ticket", "shape"],
            Action::PrImage => &["github", "pr", "panes"],
            Action::TicketImage => &["linear", "ticket", "panes"],
            Action::MissionControl => &["sidebar", "overview", "tabs"],
            Action::FindTab => &["tabs", "navigate", "find"],
            Action::ReviveWorktree => &["tabs", "claude", "reopen"],
            Action::Settings => &["settings", "config", "preferences"],
            Action::RemindTab => &["tabs", "remind", "todo"],
            Action::TabStatus => &["tabs", "status", "group"],
            Action::TabWaitOn => &["tabs", "wait", "depends", "after"],
            Action::TabNumber => &["tabs", "number", "swap", "move"],
            Action::PinTabNumber | Action::UnpinTabNumber => &["tabs", "number", "pin"],
            Action::TabTitle => &["tabs"],
            Action::TabPrs => &["pr", "github", "tabs"],
            Action::ReopenLastTab => &["tabs", "reopen", "closed"],
            // "build" and "disk" from its old name, "on the latest build on disk".
            Action::Upgrade => &[
                "switchboard",
                "update",
                "restart",
                "upgrade",
                "build",
                "disk",
            ],
            Action::HideBuildRow => &["switchboard", "restart", "build", "hide", "close"],
            Action::RestoreLayout => &["tabs", "restore", "restart", "layout"],
            Action::KeepAwake => &["system", "sleep", "awake"],
            Action::ContextMenu => &["mouse", "menus"],
        };
        tags.to_vec()
    }

    /// Its description as tmux.conf wrote one: the words, then the tags
    /// (`Split pane to the left #panes #split`).
    pub fn note(&self) -> String {
        let mut note = self.about();
        for tag in self.tags() {
            note.push_str(" #");
            note.push_str(tag);
        }
        note
    }

    /// The words and tags the palette lists it by, or `None` to leave it
    /// out: of M-1 to M-9, only the first, for all nine, as tmux.conf gave
    /// only M-1 a description.
    pub fn palette_note(&self) -> Option<(String, String)> {
        let words = match self {
            Action::SelectTab(1) => {
                "Go to a tab by number (M-1 to M-9, then more digits for a tab past 9)".to_string()
            }
            Action::SelectTab(_) => return None,
            Action::TabWaitOn if !crate::settings::is_on(crate::settings::Key::TAB_WAITS_ON) => {
                return None;
            }
            Action::Part(name) if !declared(name).is_some_and(|(c, _)| part::holds(&c.listed)) => {
                return None;
            }
            _ => self.about(),
        };
        let tags = self
            .tags()
            .iter()
            .map(|t| format!("#{t}"))
            .collect::<Vec<_>>()
            .join(" ");
        Some((words, tags))
    }

    /// Whether it opens or changes a mission control view, so a palette
    /// opened over mission control runs it there rather than closing it
    /// first.
    pub fn in_mission(&self) -> bool {
        match self {
            Action::Part(name) => declared(name).is_some_and(|(c, _)| part::holds(&c.in_mission)),
            // A view is a place on the trail: a step decides whether it
            // closes (onto a tab), as M-{, M-} and M-Tab do over it.
            Action::TabBack | Action::TabForward | Action::LastTab => true,
            _ => matches!(
                self,
                Action::MissionControl
                    | Action::Settings
                    | Action::FindTab
                    | Action::ReviveWorktree
                    | Action::ContextMenu
            ),
        }
    }

    /// The commands no key is bound to by default, which the palette lists
    /// with none (tmux.conf's `palette` key table).
    pub fn palette_only() -> Vec<Action> {
        [
            Action::ResetTips,
            Action::ToggleTheme,
            Action::WorkOnTask,
            Action::WorkOnPr,
            Action::ReviewPr,
            Action::TryBranch,
            Action::WorkOnIssue,
            Action::ContinueShaping,
            Action::ShapeNote,
            Action::ShapeNewTicket,
            Action::PrImage,
            Action::TicketImage,
            Action::Settings,
            Action::RemindTab,
            Action::TabStatus,
            Action::TabWaitOn,
            Action::TabNumber,
            Action::PinTabNumber,
            Action::UnpinTabNumber,
            Action::TabTitle,
            Action::TabPrs,
            Action::Upgrade,
            Action::HideBuildRow,
            Action::RestoreLayout,
            Action::KeepAwake,
        ]
        .into_iter()
        // The parts' commands no key is bound to by default, but for a
        // family of them made at run time.
        .chain(
            part::commands()
                .filter(|c| c.key.is_none() && !c.name.ends_with(':'))
                .map(|c| Action::part(&c.name)),
        )
        .collect()
    }
}

/// The two tables of bindings: keys pressed alone (`root`), and keys pressed
/// after the prefix.
#[derive(Clone, Debug)]
pub struct Bindings {
    pub prefix_key: Key,
    pub root: HashMap<Key, Action>,
    pub prefix: HashMap<Key, Action>,
    /// The keys pressed alone, and after the prefix, that `keys.json`
    /// binds or binds to something else, for the Keys view's "yours".
    pub yours: HashSet<Key>,
    pub yours_prefix: HashSet<Key>,
}

fn key(notation: &str) -> Key {
    Key::parse(notation)
        .unwrap_or_else(|| panic!("a default binding's key, {notation}, reads as a key"))
}

impl Default for Bindings {
    fn default() -> Bindings {
        use Action::*;
        use Direction::*;
        let mut root = HashMap::new();
        let mut bind = |k: &str, a: Action| {
            root.insert(key(k), a);
        };
        bind("M-Left", SelectPane(Left));
        bind("M-Right", SelectPane(Right));
        bind("M-Up", SelectPane(Up));
        bind("M-Down", SelectPane(Down));
        bind("M-{", TabBack);
        bind("M-}", TabForward);
        bind("M-Tab", LastTab);
        for n in 1..=9 {
            bind(&format!("M-{n}"), SelectTab(n));
        }
        bind("M-H", Split(Left));
        bind("M-J", Split(Down));
        bind("M-K", Split(Up));
        bind("M-L", Split(Right));
        bind("M-w", CloseHere);
        bind("M-=", Zoom);
        bind("C-M-S-h", Resize(Left, 5));
        bind("C-M-S-j", Resize(Down, 5));
        bind("C-M-S-k", Resize(Up, 5));
        bind("C-M-S-l", Resize(Right, 5));
        bind("M-t", NewClaudeTab);
        bind("M-n", NewClaudeTab);
        bind("M-W", WorkOnTickets);
        bind("M-B", WorkOnBranch);
        bind("M-I", WorkOnNote);
        bind("M-a", NextNeedsYou);
        bind("M-A", NextIdle);
        bind("S-F10", ContextMenu);
        bind("M-c", FocusClaude);
        #[cfg(feature = "coordinator")]
        bind("M-C", Coordinator);
        bind("M-y", CopyReply);
        bind("C-M-u", ClaudePageUp);
        bind("C-M-d", ClaudePageDown);
        bind("M-h", History);
        bind("M-g", ChoosePicture);
        bind("M-f", TogglePin);
        bind("M-p", Palette);
        bind("M-s", FocusSidebar);
        bind("M-S", ToggleSidebar);
        bind("M-Space", MissionControl);
        bind("M-j", FindTab);
        bind("M-o", ReviveWorktree);
        bind("M-T", ReopenLastTab);
        // The parts' commands their keys bind by default (src/mux/part/).
        for command in part::commands() {
            if let Some(k) = &command.key {
                bind(k, Action::part(&command.name));
            }
        }
        let mut prefix = HashMap::new();
        let mut pbind = |k: &str, a: Action| {
            prefix.insert(key(k), a);
        };
        pbind("d", Detach);
        pbind("[", CopyMode);
        pbind("c", NewTab);
        pbind("x", ClosePane);
        pbind("z", Zoom);
        pbind("?", ListKeys);
        pbind("M-b", SendPrefix);
        pbind("%", Split(Right));
        pbind("\"", Split(Down));
        // The rest of tmux's own prefix keys that have a place here: tabs
        // by number (0 the tenth), next and previous, the last one, one
        // picked from the open tabs (choose-tree's place), renamed, or
        // closed after asking; panes in turn, the last one, by arrow, and
        // grown a cell at a time with Ctrl.
        for n in 1..=9 {
            pbind(&n.to_string(), SelectTab(n));
        }
        pbind("0", SelectTab(10));
        pbind("n", NextTab);
        pbind("p", PrevTab);
        pbind("l", LastTab);
        pbind("w", FindTab);
        for command in part::commands() {
            if let Some(k) = &command.prefix_key {
                pbind(k, Action::part(&command.name));
            }
        }
        pbind("&", CloseTab);
        pbind("o", NextPane);
        pbind(";", LastPane);
        pbind("Left", SelectPane(Left));
        pbind("Right", SelectPane(Right));
        pbind("Up", SelectPane(Up));
        pbind("Down", SelectPane(Down));
        pbind("C-M-S-h", Resize(Left, 1));
        pbind("C-M-S-j", Resize(Down, 1));
        pbind("C-M-S-k", Resize(Up, 1));
        pbind("C-M-S-l", Resize(Right, 1));
        Bindings {
            prefix_key: key("M-b"),
            root,
            prefix,
            yours: HashSet::new(),
            yours_prefix: HashSet::new(),
        }
    }
}

impl Bindings {
    /// The defaults with `keys.json`'s changes, and the changes it couldn't
    /// read, in words.
    pub fn load() -> (Bindings, Vec<String>) {
        let mut bindings = Bindings::default();
        let file = crate::paths::config_dir().join("keys.json");
        let Some(text) = crate::util::read_text(&file) else {
            return (bindings, Vec::new());
        };
        let problems = match serde_json::from_str::<Value>(&text) {
            Ok(config) => bindings.apply(&config),
            Err(e) => vec![format!("{} isn't JSON: {e}", crate::paths::tilde(&file))],
        };
        (bindings, problems)
    }

    /// Applies a keys.json object; gives what it couldn't use.
    pub fn apply(&mut self, config: &Value) -> Vec<String> {
        let mut problems = Vec::new();
        if let Some(p) = config.get("prefix-key").and_then(Value::as_str) {
            match Key::parse(p) {
                Some(k) => self.prefix_key = k,
                None => problems.push(format!("prefix-key: {p} isn't a key")),
            }
        }
        for (table_name, table, yours) in [
            ("root", &mut self.root, &mut self.yours),
            ("prefix", &mut self.prefix, &mut self.yours_prefix),
        ] {
            let Some(entries) = config.get(table_name).and_then(Value::as_object) else {
                continue;
            };
            for (notation, action) in entries {
                let Some(k) = Key::parse(notation) else {
                    problems.push(format!("{table_name}: {notation} isn't a key"));
                    continue;
                };
                match action {
                    Value::Null => {
                        table.remove(&k);
                        yours.remove(&k);
                    }
                    Value::String(name) => match Action::parse(name) {
                        Some(a) => {
                            if table.get(&k) != Some(&a) {
                                yours.insert(k);
                            }
                            table.insert(k, a);
                        }
                        None => problems.push(format!("{table_name}: {name} isn't an action")),
                    },
                    other => problems.push(format!(
                        "{table_name}: {notation}: {other} isn't an action name"
                    )),
                }
            }
        }
        problems
    }

    /// Every binding as (keys, what it does), the prefix's after the root's,
    /// each table in key order.
    pub fn list(&self) -> Vec<(String, String)> {
        let mut root: Vec<_> = self
            .root
            .iter()
            .map(|(k, a)| (k.notation(), a.about()))
            .collect();
        root.sort();
        let mut prefix: Vec<_> = self
            .prefix
            .iter()
            .map(|(k, a)| {
                (
                    format!("{} {}", self.prefix_key.notation(), k.notation()),
                    a.about(),
                )
            })
            .collect();
        prefix.sort();
        root.into_iter().chain(prefix).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c_m_u_and_c_m_d_page_claude_s_conversation_and_keys_json_can_unbind_them() {
        let mut b = Bindings::default();
        assert_eq!(b.root.get(&key("C-M-u")), Some(&Action::ClaudePageUp));
        assert_eq!(b.root.get(&key("C-M-d")), Some(&Action::ClaudePageDown));
        for a in [Action::ClaudePageUp, Action::ClaudePageDown] {
            assert_eq!(Action::parse(&a.name()), Some(a.clone()));
            assert!(a.tags().contains(&"claude"), "{a:?}");
        }
        assert!(
            b.apply(&serde_json::json!({"root": {"C-M-u": null}}))
                .is_empty()
        );
        assert_eq!(b.root.get(&key("C-M-u")), None);
    }

    #[test]
    fn m_esc_is_free_so_it_reaches_the_tab_or_closes_the_restarts_steps() {
        let b = Bindings::default();
        assert_eq!(b.root.get(&key("M-Escape")), None);
    }

    #[test]
    fn m_braces_go_back_and_forward_and_m_brackets_are_free() {
        let b = Bindings::default();
        assert_eq!(b.root.get(&key("M-{")), Some(&Action::TabBack));
        assert_eq!(b.root.get(&key("M-}")), Some(&Action::TabForward));
        assert_eq!(b.root.get(&key("M-[")), None);
        assert_eq!(b.root.get(&key("M-]")), None);
    }

    #[test]
    fn action_names_round_trip() {
        for a in [
            Action::SelectPane(Direction::Up),
            Action::SelectTab(7),
            Action::Resize(Direction::Left, 3),
            Action::Split(Direction::Down),
            Action::Detach,
            Action::CloseTab,
            Action::CloseHere,
            Action::NextPane,
            Action::LastPane,
            Action::TabBack,
            Action::TabForward,
            Action::NextNeedsYou,
            Action::NextIdle,
            Action::FocusClaude,
            Action::CopyReply,
            Action::History,
            Action::TogglePin,
            Action::Palette,
            Action::ResetTips,
            Action::ChoosePicture,
            Action::ToggleTheme,
            Action::FocusSidebar,
            Action::ToggleSidebar,
            #[cfg(feature = "coordinator")]
            Action::Coordinator,
            Action::MissionControl,
            Action::FindTab,
            Action::ReviveWorktree,
            Action::Settings,
            Action::RemindTab,
            Action::TabTitle,
            Action::TabWaitOn,
            Action::TabNumber,
            Action::PinTabNumber,
            Action::UnpinTabNumber,
            Action::TabPrs,
            Action::ReopenLastTab,
            Action::TryBranch,
            Action::Upgrade,
            Action::HideBuildRow,
            Action::RestoreLayout,
            Action::KeepAwake,
            Action::ContextMenu,
            Action::ShapeNote,
            Action::ShapeNewTicket,
            Action::PrImage,
            Action::TicketImage,
            Action::part("pr-view"),
            Action::part("mission-landing"),
            Action::part("mission-plugin:deploys"),
        ] {
            assert_eq!(Action::parse(&a.name()), Some(a));
        }
        assert_eq!(
            Action::parse("resize-up"),
            Some(Action::Resize(Direction::Up, 5))
        );
        assert_eq!(Action::parse("select-tab-0"), None);
        assert_eq!(Action::parse("fly"), None);
    }

    #[test]
    fn alt_shift_t_reopens_the_last_closed_tab() {
        let b = Bindings::default();
        let pressed = b.root.get(&key("M-T")).cloned().unwrap();
        assert_eq!(pressed, Action::ReopenLastTab);
        assert!(Action::palette_only().contains(&Action::TabTitle));
        assert!(!b.root.values().any(|a| *a == Action::TabTitle));
    }

    #[test]
    fn alt_shift_s_turns_the_sidebar_on_or_off() {
        let b = Bindings::default();
        assert_eq!(b.root.get(&key("M-S")), Some(&Action::ToggleSidebar));
        assert_eq!(b.root.get(&key("M-s")), Some(&Action::FocusSidebar));
        assert!(!Action::palette_only().contains(&Action::ToggleSidebar));
    }

    #[test]
    fn shift_f10_opens_the_context_menu() {
        let b = Bindings::default();
        assert_eq!(
            b.root.get(&Key::parse("S-F10").unwrap()),
            Some(&Action::ContextMenu)
        );
    }

    #[test]
    fn ctrl_alt_shift_with_a_vim_direction_moves_the_divider() {
        let b = Bindings::default();
        assert_eq!(
            b.root.get(&key("C-M-S-h")),
            Some(&Action::Resize(Direction::Left, 5))
        );
        assert_eq!(
            b.root.get(&key("C-M-S-j")),
            Some(&Action::Resize(Direction::Down, 5))
        );
        assert_eq!(
            b.prefix.get(&key("C-M-S-l")),
            Some(&Action::Resize(Direction::Right, 1))
        );
        assert_eq!(b.root.get(&key("M-S-Left")), None);
        assert_eq!(b.prefix.get(&key("C-Left")), None);
    }

    #[test]
    fn the_keys_keys_json_binds_are_yours_and_the_defaults_are_not() {
        let mut b = Bindings::default();
        let problems = b.apply(&serde_json::json!({
            "root": { "M-z": "new-tab", "M-j": "find-tab", "M-w": null },
            "prefix": { "y": "copy-mode" },
        }));
        assert!(problems.is_empty(), "{problems:?}");
        let k = |n: &str| Key::parse(n).unwrap();
        assert!(b.yours.contains(&k("M-z")));
        assert!(
            !b.yours.contains(&k("M-j")),
            "bound to what it already does"
        );
        assert!(!b.yours.contains(&k("M-w")), "unbound");
        assert!(!b.yours.contains(&k("M-t")));
        assert!(b.yours_prefix.contains(&k("y")));
        assert!(Bindings::default().yours.is_empty());
    }

    #[test]
    fn the_views_menu_and_the_trail_run_over_mission_control() {
        assert!(Action::part("mission-views").in_mission());
        // A view is a place on the trail, so listing it closes nothing.
        assert!(Action::part("tab-trail").in_mission());
    }

    #[test]
    fn notes_read_as_tmux_confs() {
        assert_eq!(
            Action::Split(Direction::Left).note(),
            "Split pane to the left #panes #split"
        );
        assert_eq!(
            Action::Resize(Direction::Down, 5).note(),
            "Move the pane's divider down #panes #resize"
        );
        assert_eq!(
            Action::Resize(Direction::Up, 2).about(),
            "Move the pane's divider up by 2"
        );
        assert_eq!(
            Action::SelectTab(1).palette_note().unwrap().0,
            "Go to a tab by number (M-1 to M-9, then more digits for a tab past 9)"
        );
        assert_eq!(Action::SelectTab(4).palette_note(), None);
    }
}

#[cfg(test)]
mod declared {
    use super::*;

    /// Each setting a command's listing or running in mission control waits
    /// on is a setting, and each view one mission control has, so a name
    /// misspelled never hides a command or keeps it out of mission control.
    #[test]
    fn every_when_names_a_setting_or_a_view() {
        use switchboard_plugin_api::When;
        let slugs: Vec<String> = crate::mission::ViewId::built_in()
            .iter()
            .map(|v| v.slug())
            .collect();
        for command in part::commands() {
            for when in [&command.listed, &command.in_mission] {
                match when {
                    When::Settings(names) => {
                        for name in names {
                            assert!(
                                crate::settings::Key::ALL.iter().any(|k| k.as_str() == name),
                                "{name}"
                            );
                        }
                    }
                    When::View(slug) => assert!(slugs.contains(slug), "{slug}"),
                    When::InFront(app) => assert!(
                        crate::views::IN_FRONT.iter().any(|(a, _)| a == app),
                        "{app}"
                    ),
                    When::Always | When::Never => {}
                }
            }
        }
    }

    /// Every command as the palette and keys.json had it before the parts
    /// declared their commands in their manifests: its name, about, detail,
    /// tags and keys, and what the former names and a plugin's view read as.
    #[test]
    fn every_command_is_as_it_was() {
        let defaults = Bindings::default();
        let keys = |a: &Action| {
            let root = defaults.root.iter().filter(|(_, b)| *b == a);
            let prefix = defaults.prefix.iter().filter(|(_, b)| *b == a);
            let mut keys: Vec<String> = root
                .map(|(k, _)| k.notation())
                .chain(prefix.map(|(k, _)| format!("prefix {}", k.notation())))
                .collect();
            keys.sort();
            keys.join(" ")
        };
        let mut actions = Action::palette_only();
        actions.extend(
            defaults
                .root
                .values()
                .chain(defaults.prefix.values())
                .cloned(),
        );
        let mut seen = HashSet::new();
        let mut lines: Vec<String> = actions
            .into_iter()
            .filter(|a| seen.insert(a.name()))
            .map(|a| {
                let (about, detail, tags) = (a.about(), a.detail(), a.tags().join(" "));
                format!("{}\t{about}\t{detail}\t{tags}\t{}", a.name(), keys(&a))
            })
            .collect();
        for name in [
            "mission-merge-queues",
            "mission-closed",
            "mission-sessions",
            "mission-plugin:deploys",
        ] {
            let a = Action::parse(name).unwrap();
            let (about, detail, tags) = (a.about(), a.detail(), a.tags().join(" "));
            lines.push(format!(
                "{name}\t-> {}\t{about}\t{detail}\t{tags}",
                a.name()
            ));
        }
        lines.sort();
        // The browser view's commands are there only with its feature.
        let before: Vec<&str> = include_str!("commands_before.tsv")
            .lines()
            .filter(|l| cfg!(feature = "browser") || !l.starts_with("browse-"))
            .collect();
        assert_eq!(lines, before);
    }
}

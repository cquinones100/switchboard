//! Which side of the core protocol (crates/protocol) each command belongs
//! to: the server's, sent by its name to run on a
//! thing by its exact id, or the frontend's own, which it does itself and
//! never sends. Every `Action` and every part's palette command is sorted
//! here, a family of them (a name ending in `:`) once, by its prefix.
//!
//! The server's is whatever changes what others see (a tab, a pane, a
//! setting), starts work or a program, or reads what a frontend hasn't: a
//! service, a pane's text. A view opened in a pane is among them, since the
//! pane is there for every frontend. The frontend's own is what only moves
//! around its screen, arranges it or opens a part of it, which a frontend
//! sending it is refused (src/mux/frontends/actions.rs).

use switchboard_protocol::action::names;

use super::keys::Action;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Server,
    Frontend,
}

/// Whose an action is, none for a part's command not sorted yet, which the
/// test below fails on.
pub fn side(action: &Action) -> Option<Side> {
    let side = match action {
        Action::Part(name) => return part_side(name),
        Action::NewTab
        | Action::Split(_)
        | Action::ClosePane
        | Action::CloseHere
        | Action::CloseTab
        | Action::CopyReply
        | Action::TogglePin
        | Action::ResetTips
        | Action::ToggleTheme
        | Action::NewClaudeTab
        | Action::WorkOnTickets
        | Action::WorkOnBranch
        | Action::WorkOnTask
        | Action::WorkOnPr
        | Action::ReviewPr
        | Action::TryBranch
        | Action::WorkOnNote
        | Action::WorkOnIssue
        | Action::ContinueShaping
        | Action::ShapeNote
        | Action::ShapeNewTicket
        | Action::PrImage
        | Action::TicketImage
        | Action::RemindTab
        | Action::TabStatus
        | Action::TabWaitOn
        | Action::TabNumber
        | Action::PinTabNumber
        | Action::UnpinTabNumber
        | Action::TabPrs
        | Action::ReopenLastTab
        | Action::Upgrade
        | Action::RestoreLayout
        | Action::KeepAwake
        // It gives Claude what the diff's cursor is on, and ends a view in
        // Claude's place.
        | Action::FocusClaude
        // What these show, the server alone has: a tab's name can be its
        // title cut short.
        | Action::TabTitle
        | Action::History => Side::Server,
        Action::SelectPane(_)
        | Action::PrevTab
        | Action::NextTab
        | Action::LastTab
        | Action::TabBack
        | Action::TabForward
        | Action::SelectTab(_)
        | Action::NextPane
        | Action::LastPane
        | Action::Zoom
        | Action::Resize(..)
        | Action::Detach
        | Action::CopyMode
        | Action::SendPrefix
        | Action::ListKeys
        | Action::NextNeedsYou
        | Action::NextIdle
        | Action::ClaudePageUp
        | Action::ClaudePageDown
        | Action::Palette
        | Action::ChoosePicture
        | Action::FocusSidebar
        | Action::ToggleSidebar
        | Action::MissionControl
        | Action::FindTab
        | Action::ReviveWorktree
        | Action::Settings
        | Action::HideBuildRow
        | Action::ContextMenu => Side::Frontend,
        #[cfg(feature = "coordinator")]
        // It starts the coordinator's Claude when none runs.
        Action::Coordinator => Side::Server,
    };
    Some(side)
}

/// The core protocol's actions a command is, when a frontend that draws its own
/// palette runs one of them in its place: two for one that goes back and forth,
/// of which one is allowed at a time.
pub fn core_actions(action: &Action) -> &'static [&'static str] {
    match action {
        Action::NewClaudeTab => &[names::NEW_CLAUDE],
        Action::CloseTab => &[names::CLOSE_TAB],
        Action::ClosePane => &[names::END_PANE],
        Action::TogglePin => &[names::FLAG, names::UNFLAG],
        Action::RemindTab => &[names::REMIND],
        _ => &[],
    }
}

fn part_side(name: &str) -> Option<Side> {
    let names =
        |sorted: &&str| *sorted == name || (sorted.ends_with(':') && name.starts_with(*sorted));
    if SERVER.iter().any(names) {
        Some(Side::Server)
    } else if FRONTEND.iter().any(names) {
        Some(Side::Frontend)
    } else {
        None
    }
}

/// The parts' commands that are the server's. A view's own (`pr-view-open`)
/// are each a command of the app in a pane, which one action runs
/// (`switchboard_protocol::action::names::RUN_IN_APP`).
const SERVER: &[&str] = &[
    "attach-note",
    "aws-login",
    "behavior-map",
    "behavior-map-toggle",
    "browse-artifacts",
    "browse-new",
    "browse-newest-artifact",
    "browse-open",
    "browse-sign-in",
    "check-setup",
    "choose-tab-note",
    "choose-ticket",
    "clear-diff-cache",
    "clear-image-cache",
    "copy-diff-story",
    "copy-link",
    "copy-mentioned-tab",
    "copy-pr-number",
    "copy-pr-url",
    "copy-ticket-id",
    "copy-ticket-url",
    "diff",
    "diff-working-tree",
    "failing-checks",
    "go-to-mentioned-tab",
    "habits-report",
    "health",
    "lazygit",
    "new-routine",
    "note-tab",
    "notes",
    "notes-beside",
    "open-code",
    "open-linear-project",
    "open-link",
    "open-link-being-read",
    "open-link-beside",
    "open-media",
    "open-merge-queue",
    "open-pr",
    "open-pr-beside",
    "open-pr-number",
    "open-repo",
    "open-repo-beside",
    "open-slack-message",
    "open-ticket",
    "open-ticket-beside",
    "open-ticket-id",
    "phone-app",
    "pr-view",
    "pr-view-failing-checks",
    "pr-view-open",
    "pr-view-read-again",
    "pr-view-resolve-conflicts",
    "pr-view-tab-prs",
    "read-link",
    "refresh-view",
    "rename-tab",
    "resolve-conflicts",
    "run-setup",
    "search-everything",
    "search-github",
    "search-linear",
    "search-notes",
    "search-slack",
    "search-tabs",
    "send-reply",
    "setup-part",
    "stop-phone-app",
    "sync-your-files",
    "test-phone-push",
    "ticket-view",
    "ticket-view-open",
    "ticket-view-read-again",
    "update-main",
    "update-switchboard",
    "work-note-continuously",
];

/// The parts' commands that are the frontend's own.
const FRONTEND: &[&str] = &[
    "default-width",
    "go-to-tab",
    "keys-view",
    "mission-autopilot",
    "mission-calendar",
    "mission-ci",
    "mission-inbox",
    "mission-keys",
    "mission-landing",
    "mission-notifications",
    "mission-plugin:",
    "mission-prs",
    "mission-reminders",
    "mission-reopen",
    "mission-resources",
    "mission-routines",
    "mission-settings",
    "mission-slack",
    "mission-tickets",
    "mission-usage",
    "mission-views",
    "notifications",
    "pane-nav",
    "sidebar-all",
    "sidebar-default-width",
    "sidebar-repo",
    "sidebar-select",
    "tab-trail",
    "take-pane-off",
    "tool-alone",
    "tool-beside",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::part;
    use std::collections::BTreeSet;

    /// `side`'s own match holds every `Action` of the core's: one it doesn't
    /// sort fails to compile.
    #[test]
    fn every_parts_command_is_the_servers_or_the_frontends_own() {
        let declared: BTreeSet<&str> = part::commands().map(|c| c.name.as_str()).collect();
        let unsorted: Vec<&&str> = declared
            .iter()
            .filter(|name| side(&Action::part(name)).is_none())
            .collect();
        assert!(
            unsorted.is_empty(),
            "sort these in SERVER or FRONTEND: {unsorted:?}"
        );
        let sorted: Vec<&str> = SERVER.iter().chain(FRONTEND).copied().collect();
        let once: BTreeSet<&str> = sorted.iter().copied().collect();
        assert_eq!(sorted.len(), once.len(), "a command is sorted twice");
        // A build with a plugin left out has none of its commands.
        let every_plugin_is_in = cfg!(all(
            feature = "phone",
            feature = "routines",
            feature = "browser"
        ));
        if every_plugin_is_in {
            let gone: Vec<&&str> = once.difference(&declared).collect();
            assert!(gone.is_empty(), "no part declares these: {gone:?}");
        }
    }

    #[test]
    fn a_family_is_sorted_by_its_prefix() {
        assert_eq!(
            side(&Action::part("mission-plugin:deploys")),
            Some(Side::Frontend)
        );
        assert_eq!(side(&Action::part("no-such-command")), None);
    }
}

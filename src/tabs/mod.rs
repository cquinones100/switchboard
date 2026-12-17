//! What a tab is called and what color it wears, as the tmux version's tab
//! bar showed them: tmux/tab-label.sh's label, tmux/accent-color.sh's color
//! and name, tmux/path-facts.sh's answer per directory, tmux/window-pr.sh's
//! PR prefix and tmux/ticket-title.sh's ticket title, put together for each
//! tab as tmux/window-names.sh did.
//!
//! The rule the scripts lived by holds here too: naming a tab runs on every
//! focus and tick, so nothing in it waits on the network or starts a
//! process. A directory's branch is read from git's own files, and a PR or
//! a ticket's title is asked for in the background and shown once known.
//!
//! - `color`: the color key, its hash and the color, and the directory's
//!   name; what the Claude statusline will call to keep the same color.
//! - `git`: where a directory sits in git, from git's files.
//! - `label`: the label's rules, with nothing in them that reads or asks.
//! - `title`: M-T's box, a tab's whole title and what is known of it.
//! - `names`: what is kept per directory and per lookup, and the lookups.
//! - `prs`: every PR a tab follows, its session's and its branch's, and
//!   which is current.
//! - `waits`: the tabs a tab waits on (`@tab_waits_on`), and a loop among
//!   them.
//! - `pins`: a tab pinned to its number, and the numbers closed pinned
//!   tabs hold.
//! - `numbers`: a tab moved to another number, swapping with the tab
//!   there, and pinned to it (`Server::move_tab_to_number`).
//! - `beside`: what a new tab opens beside its pane, and when it gives way.
//! - `serve`: the server's side: naming the tabs, and what later parts read
//!   (`Server::tab_label`, `tab_color`, `tab_path`, `tab_pr`).

pub mod beside;
pub mod color;
pub mod git;
pub mod label;
pub mod names;
pub mod numbers;
pub mod pins;
pub mod prs;
pub mod serve;
pub mod title;
pub mod waits;

use std::collections::HashMap;

use crate::mux::TabId;

pub use color::{
    GRAY, Rgb, Shade, accent_color, accent_color_of, color_key, color_key_of, statusline_color,
};
pub use names::{Answer, Names};
pub use serve::Shown;

/// When a tab opened, in seconds (`Server::new_tab` sets it as every tab
/// opens): saved with its other options, so its age survives a restart and
/// an upgrade; a tab from a build before it has none, and shows no age.
pub const OPENED: &str = "@tab_opened";

/// The tab option a build before runs were headless marked a routine's tab
/// with, saved with the layout: such a tab, brought back, is still taken
/// for a tab kept for a routine (the relay and the Slack view pass it over).
pub const ROUTINE_MARK: &str = "@routine";
/// The tab option such a build kept when its routine runs next, for the
/// sidebar's "routine · next 2:30", taken off any tab still carrying it.
pub const ROUTINE_NEXT: &str = "@routine_next";

/// When a tab opened, from its options; none when unset or zero.
pub fn opened(opts: &std::collections::BTreeMap<String, String>) -> Option<i64> {
    opts.get(OPENED)
        .and_then(|v| v.trim().parse::<i64>().ok())
        .filter(|s| *s > 0)
}

/// How long a tab has been open (`1h12m`), from its options; none for a
/// tab with no opening time.
pub fn age(opts: &std::collections::BTreeMap<String, String>, now_secs: i64) -> Option<String> {
    opened(opts).map(|at| crate::ui::when::span(now_secs - at))
}

/// What a pane of a tab named from a linked worktree while the pane was in
/// it notes (`Server::follow_worktree_panes`), as its `@tab_worktree_note`
/// option, so it is saved and handed over with the layout: the worktree,
/// its main clone, the name the tab would keep as the pane arrives there,
/// whether it has arrived since it was last in the worktree, and whether
/// the tab has kept a name from that worktree since, which a removal of the
/// worktree then doesn't keep again.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct WorktreeNote {
    pub worktree: std::path::PathBuf,
    pub main: std::path::PathBuf,
    pub name: String,
    pub arrived: bool,
    #[serde(default)]
    pub spent: bool,
}

/// What the server keeps for the tab bar: each directory's answer and its
/// lookups, and what each tab shows.
#[derive(Default)]
pub struct TabNames {
    pub names: Names,
    pub shown: HashMap<TabId, Shown>,
    /// Whether what the last server kept (`names.restore`) has been read.
    pub restored: bool,
    /// The merged or closed PRs a tab's session opened that were seen so,
    /// the tab in front of someone, by the tab and the PR's key: each is
    /// taken off the tab's list at the lookups' next answer.
    pub finished_seen: std::collections::HashSet<(TabId, String)>,
}

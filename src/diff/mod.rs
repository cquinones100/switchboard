//! M-d's diff in the workspace: the server's side of it. The diff itself
//! is a crate of its own, `switchboard-diff` (crates/diff), an app that
//! runs alone in any terminal and the first plugin on Switchboard's plugin
//! API (`switchboard-plugin-api`): it never depends on this crate, and
//! reaches the workspace only through the API's `Host`. What is here is
//! what loads it and answers it, ported from the scripts around M-d
//! (tmux/pane-in-place.sh, lib/sidebar/story-ahead.js).
//!
//! Under tmux, M-d ran a stripped-down Neovim in a pane's place; here it is
//! `switchboard diff`, which the server runs in the pane's place
//! (`in_place`), the pane parked until the diff ends, and which loads the
//! plugin in its own process (`main`).
//!
//! - `host`: this program answering the diff for the workspace.
//! - `front`: M-p with the diff in front, on the diff's pane's socket.
//! - `ahead`: which tab's new commit the diff is handed to tell ahead.
//! - `in_place`: a tool in a pane's place, in the server.
//! - `serve`: the server's keys: M-d, lazygit in a pane's place, and the
//!   palette's commands.
//!
//! The diff's own modules are given at the paths they had (`diff::git`,
//! `diff::story`, `diff::tell` and the rest), for the parts that read a
//! change or a story themselves (`switchboard diff-story`, the keys list).

use std::path::PathBuf;
use std::process::ExitCode;

pub mod ahead;
pub mod front;
pub mod host;
pub mod in_place;
pub mod serve;

pub use switchboard_diff::{
    app, clear, git, habits, highlight, order, place, runs, sides, story, tell,
};
use switchboard_plugin_api::Plugin;

/// The pane option the diff keeps what its cursor is on in, as JSON
/// (`switchboard_plugin_api::Here`), which `M-c` pastes into the tab's
/// Claude (`Server::focus_claude`). It goes with the diff
/// (`respawn::PROGRAM_MARKS`) and is never saved with the layout.
pub const HERE: &str = "@diff_here";

/// The names of the diff's commands, and lazygit's and a tool's in a
/// pane's place, as keys.json binds them.
pub mod commands {
    pub const DIFF: &str = "diff";
    pub const TOOL_BESIDE: &str = "tool-beside";
    pub const TOOL_ALONE: &str = "tool-alone";
    pub const COPY_STORY: &str = "copy-diff-story";
    pub const LAZYGIT: &str = "lazygit";
    pub const WORKING_TREE: &str = "diff-working-tree";
    pub const CLEAR_CACHE: &str = "clear-diff-cache";
}

/// Its commands, for the palette and keys.json, each with its key by
/// default.
pub fn manifest() -> switchboard_plugin_api::Manifest {
    use commands::*;
    switchboard_plugin_api::Manifest::new("diff", "")
        .palette(
            DIFF,
            "Open the branch's diff against its PR's base in place of this pane, or close it",
            "The base is the PR's base branch, else origin's default, fetched first. It runs to the working tree. With nothing to show, a box says so and the pane stays.",
            &["git", "diff", "review"],
            Some("M-d"),
        )
        .palette(
            TOOL_BESIDE,
            "Show the pane a tool stands in for (the diff, lazygit) beside it, on its left",
            "The parked pane comes back on the tool's left at half the width, so a Claude session and its diff sit side by side. Listed only where a tool stands in for a pane; M-d in either pane closes the diff.",
            &["panes", "split"],
            None,
        )
        .palette(
            TOOL_ALONE,
            "Show a tool in place of a pane alone again, full width",
            "The pane brought beside the tool is parked again, its program still running, and takes its whole place back when the tool closes. Listed only where a tool stands in for a pane.",
            &["panes", "split"],
            None,
        )
        .palette(
            COPY_STORY,
            "Copy the diff's story (M-d) as Markdown, to share it",
            "It takes the diff menu's Copy the story as Markdown: each page's number, title and why, its files, and each change's note as path:line. Listed only while the diff is open; with no story told yet, it says so.",
            &["git", "diff", "review", "story", "diffview"],
            None,
        )
        .palette(
            LAZYGIT,
            "Open lazygit beside this pane, or in its place, or quit it",
            "Beside a narrow lone pane it takes the side panel, closing the views there as M-v does, whichever pane has the focus; else it takes the pane's place, the pane parked behind it. It runs in the pane's directory, and quits with its own Ctrl-c rather than q, which would land in a commit message. lazygit isn't shipped with Switchboard; without it, a box says so.",
            &["git", "commit", "stage"],
            None,
        )
        .palette(
            WORKING_TREE,
            "Open the changes not yet committed, staged and not, in place of this pane, or close them",
            "Unstaged changes are listed under Changes and staged ones under Staged changes, with the diff's own keys. Its story reads the staged changes first, with no commit messages; M-d closes it too.",
            &["git", "diff", "review", "stage"],
            None,
        )
        .palette(
            CLEAR_CACHE,
            "Clear this tab's diff cache (M-d): the story, file order and PR base kept for its branch",
            "It works from any pane of the tab, the diff open or not, so the next M-d asks Haiku again. A story being told right now is kept, and a box says how many files went or why the change couldn't be read.",
            &["git", "diff", "story", "cache"],
            None,
        )
}

/// The diff, as the plugin it is.
pub fn plugin() -> &'static dyn Plugin {
    &switchboard_diff::Diff
}

/// `switchboard diff [--base <ref> | --working] [--resize-key <key>
/// <columns>]... [dir]`: the diff run on this terminal, loaded as a
/// plugin (a build can't load one built for a newer protocol) with this
/// program answering for the workspace (`host`). `switchboard diff --ahead
/// [--plan <note>] [dir]` hands it a tab's new commit instead (`ahead`):
/// its story told and kept for M-d, with nothing drawn, the tab's plan note
/// (a path in the notes directory) its context.
pub fn main(args: Vec<String>) -> ExitCode {
    if let Err(why) = plugin().manifest().check() {
        eprintln!("switchboard diff: {why}");
        return ExitCode::FAILURE;
    }
    if !args.iter().any(|a| a == "--ahead" || a == "--plan") {
        let code = plugin().run("switchboard diff", args, host::core());
        front::close();
        return code;
    }
    let mut plan = String::new();
    let mut ahead = false;
    let mut dir = None;
    let mut rest = args.into_iter();
    while let Some(arg) = rest.next() {
        match arg.as_str() {
            "--ahead" => ahead = true,
            "--plan" => match rest.next() {
                Some(p) => plan = p,
                None => return usage(),
            },
            _ if arg.starts_with('-') => return usage(),
            _ => dir = Some(PathBuf::from(arg)),
        }
    }
    if !ahead {
        return usage();
    }
    let dir = dir
        .filter(|d| !d.as_os_str().is_empty())
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| crate::paths::home()));
    ahead::main(&dir, &plan)
}

fn usage() -> ExitCode {
    eprintln!(
        "Usage: switchboard diff [--base <ref> | --working] [--ahead [--plan <note>]] [--resize-key <key> <columns>]... [dir]"
    );
    ExitCode::from(2)
}

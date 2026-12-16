//! The diff: a branch's changes as GitHub's "Files changed" shows them,
//! side by side in a terminal, told as a story. It is the first plugin on
//! Switchboard's plugin API.
//!
//! It runs two ways, the same program in both:
//!
//! - alone, as `switchboard-diff` (src/main.rs), in any terminal and any
//!   repository, with no server: it answers for the workspace itself
//!   (`host::Alone`);
//! - in the workspace, as `switchboard diff`, which M-d runs in a pane's
//!   place: `switchboard` loads it in its own process through the API's
//!   `Plugin` (`Diff`) and answers what it asks (`Host`).
//!
//! It reaches the workspace only through that API (`host`): its settings,
//! its folders, the pull request's base, whether a directory holds someone
//! else's code, the request audit, the tab's plan note, and the server's
//! commands (saying something in a box, the pane beside, a file opened
//! below). Of the workspace's crates it depends on `switchboard-plugin-api`
//! and `switchboard-ui` alone, so the compiler holds that. What it runs
//! (git, `claude`, your editor) is given its options as it starts, by
//! flags or environment, never by a change to that program's own config.
//!
//! - `git`: what the branch is compared with, and the change itself.
//! - `order`: the files in reading order, generated files last.
//! - `sides`: one file's two sides lined up, its changed words, its folds.
//! - `highlight`: syntax colours.
//! - `story`: the diff told as a story: what Haiku reads, its answer read.
//! - `place`: the story told placed against the diff shown, every hunk
//!   in one chapter and the counts adding up.
//! - `plan`: the story's plan as one figure, and each chapter's strip.
//! - `tell`: telling it, cached, and followed while another program tells it.
//! - `trusted`: whose code the standalone diff looks in for habits.
//! - `habits`: the story read against the repository for an AI-written
//!   change's habits, once it is told.
//! - `runs`: what the change does when it runs, on both sides, read.
//! - `app`: the program on the screen.
//! - `ahead`: a commit's story told ahead of time, the event the workspace
//!   hands it.
//! - `clear`: what it keeps of a branch removed.
//! - `host`: who answers for the workspace.

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;

use serde_json::json;
use switchboard_plugin_api::{Event, Host, Manifest, Plugin, Scope, Setting};

pub mod ahead;
pub mod app;
pub mod clear;
pub mod git;
pub mod habits;
pub use switchboard_highlight as highlight;
pub mod host;
pub mod order;
pub mod place;
pub mod plan;
pub mod runs;
pub mod schema;
pub mod sides;
pub mod story;
pub mod tell;
pub mod trusted;

use host::{paths, requests, settings};

/// SHA-256 of `data`, a story's and an order's cache key.
fn sha256(data: &[u8]) -> Vec<u8> {
    use sha2::Digest;
    sha2::Sha256::digest(data).to_vec()
}
use switchboard_plugin_api::sdk as util;

/// The diff as a plugin, which the workspace loads in its own process.
pub struct Diff;

/// What the diff says of itself: every setting of its own it reads, with
/// its default, its name and what it does (the same as `switchboard`'s
/// `assets/settings.json` lists it with, which a test there keeps so), so
/// the workspace's Settings, drawn from that file, and the diff's own
/// settings view, alone, drawn from this, say the same. One only the
/// workspace has a use for (a pane beside) is left out of that view, and
/// one that would be the diff alone's is in no list of the workspace's.
pub fn manifest() -> Manifest {
    Manifest::new("diff", env!("CARGO_PKG_VERSION"))
        .command(
            "diff",
            "The branch's changes against its PR's base, told as a story (M-d runs it in a pane's place)",
        )
        .key(
            "M-d",
            "Open the branch's diff against its PR's base in place of this pane, or close it",
        )
        .settings(vec![
            Setting::new("diff_story", true)
                .said(
                    "Diff told as a story",
                    "M-d tells the diff as a story Claude writes from the committed diff and the commits' messages (Haiku, or Sonnet for a large change, as \"Model that tells the diff's story\" picks) and shows it in the Story view, the view M-d opens in unless Diff was the one used last: the case (the problem, Before and After, the plan as one figure, why, what instead and what to watch) beside an outline of its chapters, each chapter read alone in one column with its claim and its changes. Every change is in one chapter, those no chapter explains under Also changed and the tests under Tests, generated files left out; the plain Diff is a view of its own (the switcher at the top, or { and }), and the menu copies the story as Markdown. Once it is told, a second Claude reads the change against the rest of the repository, in the workspace or a story told ahead in a trusted worktree only, and in the diff alone once you say yes to its question, with nothing but Read, Grep and Glob on the worktree (what git ignores, .env among it, denied), and names under each chapter's watch line the habits an AI-written change often has: code repeating code already there, a much shorter way, a similar feature done another way, each with the places it names, and moves the hunks no claim needs into Could be cut. Off, M-d shows the Diff alone and nothing reads the repository. Sends the committed diff's text (the uncommitted changes too in a diff opened on them alone with --working, as M-p's \"Open the changes not yet committed\" does), the commit messages and the files of the repository the look for habits reads to Claude, or its paths and line counts when it asks only for a reading order",
                ),
            // A choice of three, which the diff's own settings view, of
            // on/off rows, can't take: set in the workspace's Settings,
            // or by hand in the diff's own settings file alone.
            Setting::new("diff_story_model", "size")
                .said(
                    "Model that tells the diff's story",
                    "Which model tells M-d's story: by size, Sonnet for a change of more than 20 files or 1,500 changed lines and Haiku for any other; or always Haiku, or always Sonnet. A story that reads the tab's plan (diff_story_plan) is always told by Haiku, the plan going to Haiku alone. A story keeps the model that told it until the menu's Tell it again",
                )
                .only(Scope::Workspace),
            Setting::new("diff_story_ahead", true)
                .said(
                    "Diff story told ahead",
                    "When a tab's branch has a new commit, its M-d story is told in the background, so M-d opens on it at once rather than waiting under its cover; sends that branch's diff and commit messages to Claude (Haiku, or Sonnet for a large change, as \"Model that tells the diff's story\" picks) for each new commit, then looks for its habits in the repository, reading its files there, a run taking up to eleven minutes; off, neither runs ahead",
                )
                .only(Scope::Workspace),
            Setting::new("diff_story_plan", false)
                .said(
                    "Diff story reads the tab's plan",
                    "M-d's story, told ahead or on opening, is given the tab's plan note (an autopilot item's plan) as well as the commits, so its case and chapters can say what problem each solves and what was passed over; off, it reads the commits and the diff alone. Sends the plan note's words to Claude (Haiku, which tells every story that reads the plan)",
                )
                .only(Scope::Workspace),
            Setting::new("diff_side_by_side", true)
                .said(
                    "Diff side by side",
                    "M-d's Story view draws a change side by side, the old lines at the left and the new beside them, wherever its column is at least 121 columns wide; off, removed over added. Narrower, a change is always removed over added; the Diff view shows the old side and the new either way",
                ),
            Setting::new("diff_beside_share", json!("75"))
                .said(
                    "Diff's share in the side panel",
                    "How much of the width beside the sidebar M-d's diff and lazygit take when they open in the side panel: half, two thirds or three quarters, the pane narrowed to the rest while one is open and given its own width back when it closes, or the side panel alone, the pane keeping its width. Where the side panel already gives them more, they take it. Dragging the line between them resizes for that one alone",
                )
                .only(Scope::Workspace),
        ])
}

impl Plugin for Diff {
    fn manifest(&self) -> Manifest {
        manifest()
    }

    /// `<program> [--base <ref> | --working] [--resize-key <key> <columns>]... [dir]`: the change in `dir` (where it runs, else) against
    /// `<ref>`, or, without one, its PR's base as the workspace says it
    /// (alone, the default branch, or the branch it was cut from when it tracks one), to the working tree; with `--working`, the working tree's
    /// changes, staged and not; each `--resize-key` names a key
    /// bound to moving a pane's divider and the columns it moves it by (to
    /// the left when negative), which set the file list's width while the
    /// list has the keys (the workspace's default keys with none named);
    /// `--several` says the workspace's tab follows several PRs, which puts
    /// "Show another of this tab's PRs" in the menu.
    fn run(&self, program: &str, args: Vec<String>, host: Arc<dyn Host>) -> ExitCode {
        host::install(host);
        host::share_with_ui();
        let usage = || {
            eprintln!(
                "Usage: {program} [--base <ref> | --working] [--resize-key <key> <columns>]... [--several] [dir]"
            );
            ExitCode::from(2)
        };
        let mut base = None;
        let mut working = false;
        let mut dir = None;
        let mut resize_keys = Vec::new();
        let mut several = false;
        let mut rest = args.into_iter();
        while let Some(arg) = rest.next() {
            match arg.as_str() {
                "--base" => match rest.next() {
                    Some(b) if git::safe_ref(&b) => base = Some(b),
                    _ => return usage(),
                },
                // Passed by a server still running a build from before Ask
                // was removed, until it restarts on this one: taken and
                // passed over, so its M-d still opens the diff.
                "--session" | "--session-dir" => {
                    if rest.next().is_none() {
                        return usage();
                    }
                }
                // A key the diff can't take as a resize (Escape bound to
                // one) is passed over, the workspace keeping its binding.
                "--resize-key" => match (rest.next(), rest.next()) {
                    (Some(key), Some(columns)) => {
                        resize_keys.extend(app::ResizeKey::parse(&key, &columns));
                    }
                    _ => return usage(),
                },
                "--working" => working = true,
                "--several" => several = true,
                "-h" | "--help" => {
                    usage();
                    return ExitCode::SUCCESS;
                }
                _ if arg.starts_with('-') => return usage(),
                // One directory at most.
                _ if dir.is_some() => return usage(),
                _ => dir = Some(PathBuf::from(arg)),
            }
        }
        let dir = dir
            .filter(|d| !d.as_os_str().is_empty())
            .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| paths::home()));
        if working && base.is_some() {
            return usage();
        }
        // The settings Switchboard removed taken out of the diff alone's
        // own file, once the arguments are known to open it, so a usage
        // line writes nothing.
        if host::is_alone() {
            host::migrate();
        }
        app::run(dir, base, working, resize_keys, several)
    }

    /// A tab's new commit: its story told and kept, with nothing drawn, so
    /// the diff opens on it. A story told with a warning says it on stderr.
    fn on(&self, event: Event, host: Arc<dyn Host>) -> Result<(), String> {
        host::install(host);
        match event {
            Event::Commit { dir, plan } => {
                if let Some(warning) = ahead::commit(&dir, &plan)? {
                    eprintln!("{warning}");
                }
                Ok(())
            }
        }
    }
}

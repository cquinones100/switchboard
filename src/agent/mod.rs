//! What each Claude session in the workspace is doing: Claude Code's hooks
//! run `switchboard hook <event>`, which hands the hook's JSON to the server,
//! and the server marks the pane working, waiting on you, or done, which its
//! tab shows as a mark in the sidebar and its header. This is tmux/agent-state.sh on
//! the server's own model: pane options became `Agents`, a record per pane
//! the server holds, and the tmux calls became the server's own methods.
//!
//! - `state`: the record and its rules, with nothing in it that reads a
//!   file or starts a process.
//! - `sessions`: Claude Code's session files, which say which process is
//!   Claude, which session is headless and where a background job came from.
//! - `hook`: `switchboard hook`, the side Claude Code runs.
//! - `prs`: the PRs a session opens or looks at, from its tool calls.
//! - `transcript`: the one reader of Claude Code's transcripts.
//! - `screen`: the one reading of Claude's screen: its prompt, a draft, a
//!   dialog, and what answering presses.
//! - `hands_free`: what the server answers a hook with in a tab of
//!   autopilot's hands-free mode, which `hook` prints.
//! - `send`: a command sent to a tab's Claude past a draft in its prompt.
//! - `serve`: the server's side: hooks, focus, the keys, one Claude per tab.
//!
//! What it says goes in a message box (src/ui): nowhere for M-a to go, no
//! Claude for M-c, what M-y copied of its latest reply (read from the
//! transcript as the sidebar reads it), a session moved to a tab of its
//! own; a first wait or finish while you look elsewhere, the first pin, and
//! Claude's first start
//! in a worktree (its PR keys, with GitHub on), bring their tips. M-a walks
//! the sidebar's Needs you (src/sidebar), which alone can tell a tab that
//! looks done is still working in the background, and M-A its Idle.

pub mod hands_free;
pub mod hook;
pub mod http;
pub mod prs;
pub mod screen;
mod send;
pub mod serve;
pub mod sessions;
mod state;
pub mod transcript;

pub use serve::{READY_SOURCE, SEEN_DELAY, TAB_READY};
pub use state::{Agents, Context, Doing, Hook, PaneAgent, QUESTION_KINDS, State, Wait, WaitKind};

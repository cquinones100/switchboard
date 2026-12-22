//! Notes in the workspace: the server's side of it. The notes app itself
//! is a crate of its own, `switchboard-notes` (crates/notes), an app that
//! runs alone in any terminal and a plugin on Switchboard's plugin API
//! (`switchboard-plugin-api`), as the diff is: it never depends on this
//! crate, and reaches the workspace only through the API's `Host`. What is
//! here is what loads it and answers it, and Notes on the server, ported
//! from the scripts around it (tmux/notes-open.sh and the rest).
//!
//! - `host`: this program answering Notes for the workspace.
//! - `serve`: Notes on the server: M-N, M-e, a note's tab, a tab's note
//!   and the palette's commands;
//! - `spotlight`: the notes as the macOS app indexes them.
//!
//! The app's own modules are given at the paths they had (`notes::store`,
//! `notes::id`, `notes::render` and the rest), for the parts that read a
//! note themselves (wt, autopilot, `item-done`, the views' pictures).

use std::process::ExitCode;

pub mod host;
pub mod serve;
pub mod spotlight;
#[cfg(test)]
mod tests;

pub use switchboard_notes::{
    app, diagram, easy, editor, finder, fold, format, id, images, jumps, marks, menu, palette,
    plan, render, sidebar, socket, squash, store, sync, table, text,
};
use switchboard_plugin_api::Plugin;

/// Notes, as the plugin it is.
pub fn plugin() -> &'static dyn Plugin {
    &switchboard_notes::Notes
}

/// `switchboard notes`: the app run on this terminal, loaded as a plugin (a
/// build can't load one built for a newer protocol) with this program
/// answering for the workspace (`host`); `switchboard notes open <note>`,
/// `sidebar on|off` and `shown` ask the running one, as tmux/notes-open.sh
/// did.
pub fn main(args: Vec<String>) -> ExitCode {
    if let Err(why) = plugin().manifest().check() {
        eprintln!("switchboard notes: {why}");
        return ExitCode::FAILURE;
    }
    plugin().run("switchboard notes", args, host::core())
}

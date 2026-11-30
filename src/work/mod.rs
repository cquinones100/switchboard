//! Starting work: the keys, boxes and menus that open a tab on a ticket, an
//! issue, a note's item, a branch, a task or a PR (`serve.rs`, the
//! `StartWork` part), the one place that opens such a tab (`tab.rs`), Notes'
//! "Work on this item" box (`item_box.rs`), shaping a note's items as
//! tickets (`shape_note.rs`), M-p's "Try this tab's branch" (`try_tab.rs`)
//! and what the pickers last had picked (`recent.rs`). The programs these
//! tabs run (`wt`, `wtb`, `wtpr`) are in `src/cmd/`; this is the server's
//! side of them.

pub mod item_box;
pub mod recent;
pub mod serve;
pub mod shape_note;
pub mod tab;
pub mod try_tab;

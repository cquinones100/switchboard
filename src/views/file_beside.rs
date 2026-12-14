//! `switchboard view --beside <file>`: a Markdown file's view opened in the
//! tab's side panel beside the caller's pane, as `behavior-map show` opens
//! the map (src/behavior_map/serve.rs), for a draft Claude keeps writing,
//! such as `/shape`'s. Claude runs it, so it takes only an empty side
//! panel, never closing a view you may be reading there, and leaves the
//! keys in its pane, saying so where there is no room. The view's pane is
//! marked `@view_file`, a view that takes the side panel as the others do
//! (`diff::in_place`'s view marks), with the file it reads in
//! `@view_file_path`, so a second call for the same file leaves it be, and
//! one for another file reads that one in its place.
//!
//! The view follows its file itself (`follow_file`): a thread reads the
//! file's size and modified time twice a second and sends the pager the
//! new text when they change, which the pager lays out keeping the line at
//! its top, so nothing here reads the file on the server's task.

use std::path::Path;
use std::sync::mpsc::{Receiver, channel};
use std::time::{Duration, SystemTime};

use super::pager::Content;
use crate::mux::part::Ctx;
use crate::mux::server::{Reply, Server};
use crate::mux::{PaneId, TabId};

/// The option marking the view's pane.
pub const VIEW_FILE: &str = "@view_file";
/// The file the view's pane reads.
pub const VIEW_FILE_PATH: &str = "@view_file_path";

/// How often the view looks at its file.
const EVERY: Duration = Duration::from_millis(500);

/// The view of `file` in the side panel beside `pane`; what to say when
/// it can't open.
fn open(ctx: &mut dyn Ctx, tab: TabId, pane: PaneId, file: &str) -> Result<(), String> {
    let pane = crate::views::Views::work_pane(ctx, tab, pane);
    let command = vec![crate::views::exe(), "view".into(), file.into()];
    let marked = ctx.tab(tab).and_then(|t| {
        t.layout.panes().into_iter().find(|p| {
            ctx.pane(*p)
                .is_some_and(|s| s.opts.get(VIEW_FILE).is_some_and(|v| v == "1"))
        })
    });
    let view = match marked {
        Some(old)
            if ctx
                .pane(old)
                .and_then(|s| s.opts.get(VIEW_FILE_PATH))
                .map(String::as_str)
                == Some(file) =>
        {
            return Ok(());
        }
        Some(old) => {
            ctx.replace_program(old, Some(command))
                .map_err(|e| format!("Couldn't open the view: {e:#}"))?;
            old
        }
        None if ctx.side_panel_spare(tab) => ctx
            .open_in_place(pane, "view", command, None)
            .map_err(|e| format!("Couldn't open the view: {e:#}"))?,
        None => {
            return Err(
                "No empty room beside the pane for the view, which leaves what is there open"
                    .into(),
            );
        }
    };
    if let Some(slot) = ctx.pane_mut(view) {
        slot.opts.insert(VIEW_FILE.into(), "1".into());
        slot.opts.insert(VIEW_FILE_PATH.into(), file.into());
    }
    ctx.focus_pane(pane);
    Ok(())
}

impl Server {
    /// `view-beside <file>`: the file's view beside the caller's pane, the
    /// keys left with it.
    pub(crate) fn cmd_view_beside(
        &mut self,
        args: &[String],
        cwd: &Path,
        caller: Option<PaneId>,
    ) -> Reply {
        let [file] = args else {
            return Reply::fail("usage: view-beside <file>");
        };
        let Some(pane) = caller else {
            return Reply::fail("view-beside: run it in a pane, beside which it opens");
        };
        let Some(tab) = self.pane_tab(pane) else {
            return Reply::fail("view-beside: the pane is in no tab");
        };
        let file = crate::mux::commands::resolve(cwd, file);
        if !file.is_file() {
            return Reply::fail(format!("view-beside: no file at {}", file.display()));
        }
        // Its real path, so the same file named another way is still the
        // view already open.
        let file = file.canonicalize().unwrap_or(file);
        let file = file.to_string_lossy().into_owned();
        // Claude may run this in a tab behind the one you are typing in: the
        // view opens and the keys stay with Claude's pane without bringing
        // its tab to the front, as the behavior map's does.
        self.opening_beside = true;
        let opened = self.with(|_: &mut crate::views::Views, ctx| open(ctx, tab, pane, &file));
        self.opening_beside = false;
        match opened {
            Ok(()) => {
                self.beside_done(tab);
                Reply::ok("")
            }
            Err(e) => Reply::fail(e),
        }
    }
}

/// The file's size and modified time, which change when it is written.
fn stamp(file: &Path) -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(file).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// The file's text as Markdown, each time it changes on disk after now; a
/// read that fails (a write caught halfway, a file that can't be read)
/// leaves the copy shown, and the file is read again on its next change.
pub fn follow_file(file: &Path, content: fn(String) -> Content) -> Receiver<Content> {
    let (tx, rx) = channel();
    let file = file.to_path_buf();
    let mut last = stamp(&file);
    std::thread::spawn(move || {
        loop {
            std::thread::sleep(EVERY);
            let now = stamp(&file);
            if now.is_none() || now == last {
                continue;
            }
            last = now;
            let Ok(text) = std::fs::read_to_string(&file) else {
                continue;
            };
            if tx.send(content(text)).is_err() {
                return;
            }
        }
    });
    rx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rewritten_file_is_sent_again_and_an_unchanged_one_is_not() {
        let dir = std::env::temp_dir().join(format!("sb-view-follow-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("issue.md");
        std::fs::write(&file, "# One\n").unwrap();
        let rx = follow_file(&file, Content::Failed);
        assert!(rx.recv_timeout(EVERY * 3).is_err());
        std::fs::write(&file, "# Two, longer\n").unwrap();
        // Generous, so a busy computer makes the test slower rather than failed.
        match rx.recv_timeout(EVERY * 60) {
            Ok(Content::Failed(text)) => assert_eq!(text, "# Two, longer\n"),
            _ => panic!("the new text wasn't sent"),
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

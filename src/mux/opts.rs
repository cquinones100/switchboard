//! Tabs' and panes' options as the parts read and set them, moving a client
//! to a pane or a tab in whichever session it is, and `press`, the server's
//! command that types keys into a pane (src/notes/serve.rs until the parts
//! moved onto Ctx, src/mux/part/).

use std::path::PathBuf;

use super::keys::Action;
use super::server::{ClientId, Reply, Server};
use super::{PaneId, TabId};
use crate::notes::serve::commands::{ATTACH_NOTE, NOTE_TAB};
use crate::notes::serve::{SHAPE_ITEM, WORK_ON_ITEM, in_notes};

/// A pane option or tab option that is set: not empty and not "0".
fn is_on(value: Option<&String>) -> bool {
    value.is_some_and(|v| !v.is_empty() && v != "0")
}

impl Server {
    pub(crate) fn tab_opt(&self, tab: TabId, name: &str) -> Option<String> {
        self.tabs
            .get(&tab)
            .and_then(|t| t.opts.get(name))
            .filter(|v| !v.is_empty())
            .cloned()
    }

    pub(crate) fn set_tab_opt(&mut self, tab: TabId, name: &str, value: Option<&str>) {
        if let Some(t) = self.tabs.get_mut(&tab) {
            match value {
                Some(v) => t.opts.insert(name.to_string(), v.to_string()),
                None => t.opts.remove(name),
            };
        }
        self.dirty_everywhere(tab);
    }

    pub(crate) fn set_pane_opt(&mut self, pane: PaneId, name: &str, value: Option<&str>) {
        let Some(slot) = self.panes.get_mut(&pane) else {
            return;
        };
        match value {
            Some(v) => slot.opts.insert(name.to_string(), v.to_string()),
            None => slot.opts.remove(name),
        };
        let tab = slot.tab;
        self.dirty_everywhere(tab);
    }

    pub(crate) fn pane_marked(&self, pane: PaneId, name: &str) -> bool {
        self.panes
            .get(&pane)
            .is_some_and(|s| is_on(s.opts.get(name)))
    }

    /// Draws again every client of a tab's session, whichever tab it shows:
    /// the sidebar lists them all.
    pub(crate) fn dirty_everywhere(&mut self, tab: TabId) {
        if let Some(name) = self.session_of_tab(tab).map(|s| s.name.clone()) {
            self.dirty_session(&name);
        }
    }

    pub(crate) fn pane_tab(&self, pane: PaneId) -> Option<TabId> {
        self.panes.get(&pane).map(|s| s.tab)
    }

    /// The panes in a tab's layout.
    pub(crate) fn pane_count(&self, tab: TabId) -> usize {
        self.tabs.get(&tab).map_or(0, |t| t.layout.panes().len())
    }

    /// Shows a client a pane, in whichever session it is.
    pub(crate) fn go_to_pane(&mut self, client: ClientId, pane: PaneId) {
        let Some(session) = self
            .pane_tab(pane)
            .and_then(|t| self.session_of_tab(t))
            .map(|s| s.name.clone())
        else {
            return;
        };
        self.switch_client(client, &session);
        self.focus_pane(pane);
        self.uncover(client, pane);
    }

    /// Shows a client a tab, in whichever session it is.
    pub(crate) fn go_to_tab(&mut self, client: ClientId, tab: TabId) {
        let Some(session) = self.session_of_tab(tab).map(|s| s.name.clone()) else {
            return;
        };
        self.switch_client(client, &session);
        self.select_tab(&session, tab);
    }

    /// `press <name> [arg]`: runs the action named as its key would, in the
    /// client used last on the caller's session (the app's palette asks
    /// this); `note-tab` and `attach-note` take the note as `arg`. `work-on-item <note>
    /// <line>`, Notes' `gw`, is no key's: it starts work on the item on
    /// that line of the note (src/work/serve.rs). Nor is UX 2.0's
    /// `shape-item <note> <text>` (M-Enter in "Add an item": a tab whose
    /// Claude runs `/shape --notes`).
    pub fn cmd_press(&mut self, args: &[String], caller: Option<PaneId>) -> Reply {
        let opens_beside_the_caller =
            args.first().map(String::as_str) == Some(crate::code::serve::CODE_AT);
        match self.press_client(caller) {
            Some(client) if !opens_beside_the_caller => {
                self.in_guise(client, |s| s.press_named(args, caller))
            }
            _ => self.press_named(args, caller),
        }
    }

    fn press_named(&mut self, args: &[String], caller: Option<PaneId>) -> Reply {
        let Some((name, rest)) = args.split_first() else {
            return Reply::fail("press: which action?");
        };
        let arg = rest.first().filter(|a| !a.is_empty()).cloned();
        if name == WORK_ON_ITEM {
            let (Some(note), Some(line)) = (
                arg.filter(|n| in_notes(n)),
                rest.get(1).and_then(|l| l.parse::<usize>().ok()),
            ) else {
                return Reply::fail("press: work-on-item takes a note and a line number");
            };
            let Some(client) = self.press_client(caller) else {
                return Reply::fail("press: no client is attached to press it in");
            };
            self.with(|this: &mut crate::work::serve::StartWork, ctx| {
                this.on_item(ctx, client, note, line)
            });
            return Reply::ok("");
        }
        if name == SHAPE_ITEM {
            let Some(note) = arg.filter(|n| in_notes(n)) else {
                return Reply::fail(format!("press: {name} takes a note"));
            };
            let text = rest.get(1).map(|t| t.trim()).unwrap_or("").to_string();
            if text.is_empty() {
                return Reply::fail("press: shape-item takes a note and the item");
            }
            let Some(client) = self.press_client(caller) else {
                return Reply::fail("press: no client is attached to press it in");
            };
            self.with(|this: &mut crate::work::serve::StartWork, ctx| {
                this.plan_new_item(ctx, client, note, text)
            });
            return Reply::ok("");
        }
        if name == crate::code::serve::CODE_AT {
            // A file that exists, at a line, beside the pane that asked.
            let file = arg.as_deref().map(|a| match a.rsplit_once(':') {
                Some((file, line)) if line.parse::<usize>().is_ok() => file,
                _ => a,
            });
            let (Some(arg), Some(pane)) = (arg.clone(), caller) else {
                return Reply::fail("press: code-at takes <file>:<line>, from a pane");
            };
            if !file.is_some_and(|f| std::path::Path::new(f).is_file()) {
                return Reply::fail(format!("press: code-at: no such file: {arg}"));
            }
            let Some(tab) = self.pane_tab(pane) else {
                return Reply::fail("press: code-at: the pane is in no tab");
            };
            let client = self.press_client(caller);
            self.with(|p: &mut crate::code::serve::Code, ctx| {
                p.open_at(ctx, client, tab, pane, arg)
            });
            return Reply::ok("");
        }
        let Some(action) = Action::parse(name) else {
            return Reply::fail(format!("press: no action named {name}"));
        };
        let (note_tab, attach_note) = (Action::part(NOTE_TAB), Action::part(ATTACH_NOTE));
        let takes_a_note = action == note_tab || action == attach_note;
        if arg.is_some() && !takes_a_note {
            return Reply::fail(format!("press: {name} takes nothing more"));
        }
        let Some(client) = self.press_client(caller) else {
            return Reply::fail("press: no client is attached to press it in");
        };
        if action == note_tab {
            self.with(|p: &mut crate::notes::serve::Notes, ctx| p.note_tab(ctx, client, arg));
        } else if action == attach_note {
            self.with(|p: &mut crate::notes::serve::Notes, ctx| p.attach_note(ctx, client, arg));
        } else {
            self.act(client, action);
        }
        Reply::ok("")
    }

    /// The client a press runs in: the one used last on the caller's
    /// session, else the one used last.
    pub(crate) fn press_client(&self, caller: Option<PaneId>) -> Option<ClientId> {
        caller
            .and_then(|p| self.pane_tab(p))
            .and_then(|t| self.session_of_tab(t))
            .and_then(|s| self.latest_client_of(&s.name))
            .or_else(|| self.latest_client())
    }

    /// The directory a pane is in, for a picker that offers it first.
    pub(crate) fn dir_of(&self, pane: PaneId) -> Option<PathBuf> {
        self.pane_dir(pane)
    }
}

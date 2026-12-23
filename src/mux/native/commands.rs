//! The palette's commands as a native client's menu bar lists them: every
//! one `Server::commands_for` gives for it, the front app's among them and
//! the hidden ones marked, each with its key as the app takes it
//! (`mac_keys`). The client is sent the list as it attaches, as the tab, the
//! pane or the app in front changes, and as it asks (its menu bar opening);
//! only when it differs from the last. It chooses one by its name, which
//! runs it as a pick in the palette does (`Server::run_front`,
//! `Server::run_entry`).
//!
//! An app in front is asked for its commands on its socket, off the
//! server's task. One that has just opened may not answer yet, so it is
//! asked again a few times.

use std::path::PathBuf;
use std::time::Duration;

use super::mac_keys::{Pressed, marks};
use super::wire::{Command, Keys, Meta, ToNative};
use crate::mux::input::{Key, KeyCode};
use crate::mux::keys::Action;
use crate::mux::part::CtxExt;
use crate::mux::proto::ServerMsg;
use crate::mux::server::{ClientId, Server};
use crate::mux::{PaneId, TabId};
use crate::ui::palette::{self, Entry, Front, FrontEntry};

/// How many times an app in front that doesn't answer is asked again, and
/// how long after.
const TRIES: u32 = 10;
const AGAIN_AFTER: Duration = Duration::from_millis(400);

/// What is in front of a client, as far as its commands go by it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InFront {
    tab: Option<TabId>,
    pane: Option<PaneId>,
    app: Option<(Front, PathBuf)>,
}

/// The menu bar a native client holds.
#[derive(Default)]
pub(super) struct Menu {
    /// What was in front as it was last made; `None` has it and the keys
    /// made again.
    made_for: Option<InFront>,
    keys: Option<Keys>,
    sent: Option<Vec<Command>>,
    /// What each command in it runs, and what the front app last answered.
    front: Vec<FrontEntry>,
    entries: Vec<Entry>,
    answered: Option<palette::Answered>,
}

impl Server {
    /// Has every native client sent the keys and its commands again where
    /// they differ, the bindings or the settings having changed.
    pub(crate) fn native_keys_changed(&mut self) {
        for c in self.clients.values_mut() {
            if let Some(n) = c.native.as_mut() {
                n.menu.made_for = None;
                c.dirty = true;
            }
        }
    }

    /// Sends a native client what changed of its menu bar since what is in
    /// front was last looked at.
    pub(super) fn native_menu(&mut self, id: ClientId) {
        let front = self.native_in_front(id);
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let Some(n) = c.native.as_mut() else {
            return;
        };
        if n.menu.made_for.as_ref() == Some(&front) {
            return;
        }
        if n.menu.made_for.replace(front).is_none() {
            let keys = Pressed::new(&self.bindings, Meta::chosen()).table();
            if n.menu.keys.as_ref() != Some(&keys) {
                n.menu.keys = Some(keys.clone());
                let _ = c.tx.send(ServerMsg::Native(ToNative::Keys(keys)));
            }
        }
        // At once without the app's, which come as it answers.
        self.send_native_commands(id, None);
        self.ask_native_commands(id, TRIES);
    }

    fn native_in_front(&mut self, id: ClientId) -> InFront {
        InFront {
            tab: self
                .clients
                .get(&id)
                .and_then(|c| self.session(&c.session))
                .map(|s| s.current),
            pane: self.current_pane(id),
            app: self.app_in_front(id),
        }
    }

    /// Asks the app in front for its commands, again up to `tries` times
    /// while it is silent, then sends the list.
    pub(super) fn ask_native_commands(&mut self, id: ClientId, tries: u32) {
        let asked_for = self.native_in_front(id);
        let Some((app, socket)) = asked_for.app.clone() else {
            self.send_native_commands(id, None);
            return;
        };
        let ask = move || {
            for _ in 0..tries {
                let answered = palette::ask(app, &socket);
                if answered.is_some() {
                    return answered;
                }
                std::thread::sleep(AGAIN_AFTER);
            }
            palette::ask(app, &socket)
        };
        self.in_background(ask, move |ctx, answered| {
            ctx.native_answered(id, asked_for, answered);
        });
    }

    /// The app in front answered, or didn't: what came in front since is
    /// asked for itself.
    pub(crate) fn native_answered(
        &mut self,
        id: ClientId,
        asked_for: InFront,
        answered: Option<palette::Answered>,
    ) {
        if self.native_in_front(id) != asked_for {
            return;
        }
        // One too busy to answer still has the commands it last gave.
        let last = || {
            let menu = &self.clients.get(&id)?.native.as_ref()?.menu;
            let (_, socket) = asked_for.app.as_ref()?;
            menu.answered.clone().filter(|(_, _, from)| from == socket)
        };
        let answered = answered.or_else(last);
        self.send_native_commands(id, answered);
    }

    fn send_native_commands(&mut self, id: ClientId, front: Option<palette::Answered>) {
        if self.clients.get(&id).is_none_or(|c| c.native.is_none()) {
            return;
        }
        let commands = self.commands_for(id, front.as_ref());
        let list = listed(&commands, &Pressed::new(&self.bindings, Meta::chosen()));
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let Some(n) = c.native.as_mut() else {
            return;
        };
        n.menu.front = commands.front;
        n.menu.entries = commands.entries;
        n.menu.answered = front;
        if n.menu.sent.as_ref() != Some(&list) {
            n.menu.sent = Some(list.clone());
            let _ = c.tx.send(ServerMsg::Native(ToNative::Commands(list)));
        }
    }

    /// A command chosen in the menu bar, by its name. Nothing counts it as
    /// a pick of the palette's, since a Mac's own key for one (`⌘T`) comes
    /// this way too.
    pub(super) fn run_native_command(&mut self, id: ClientId, name: &str) {
        let Some(menu) = self
            .clients
            .get(&id)
            .and_then(|c| c.native.as_ref())
            .map(|n| &n.menu)
        else {
            return;
        };
        let front = menu
            .front
            .iter()
            .find(|f| f.item.value == name && !f.hidden);
        if let Some(pick) = front.map(|f| f.pick.clone()) {
            let socket = menu.answered.as_ref().map(|(_, _, s)| s.clone());
            self.run_front(id, &pick, socket.as_deref());
            return;
        }
        let entry = menu
            .entries
            .iter()
            .find(|e| e.action.name() == name && !e.hidden);
        let entry = entry.cloned();
        if let Some(entry) = entry.filter(|e| !has_macs_key(&e.action) || !self.box_waits(id)) {
            self.run_entry(id, &entry);
        }
    }

    /// Whether a box in either window keeps the keys until it is answered or
    /// closed, as a message, a tip or a picture doesn't. One run from
    /// mission control may open its box over the workspace's.
    fn box_waits(&self, id: ClientId) -> bool {
        let layers = self.clients.get(&id).map(|c| c.overlays.every());
        layers.into_iter().flatten().any(|l| {
            let stands_aside = ["mission", "message", "picture", "pictures"];
            !stands_aside.contains(&l.overlay.kind()) && !l.overlay.passes_chords_on()
        })
    }
}

/// Whether every Mac app has a key for the command, by which the app runs it
/// (macos/Sources/SwitchboardKit/Commands.swift, `Command.macs`). A box that
/// waits keeps it from running, as it takes a key of the bindings': pressed
/// twice, `⌘W` would ask twice.
fn has_macs_key(action: &Action) -> bool {
    match action {
        Action::CloseTab | Action::NewClaudeTab | Action::Settings => true,
        Action::Part(name) => name == crate::views::commands::SEARCH_EVERYTHING,
        _ => false,
    }
}

/// The commands as the menu bar lists them, the front app's first.
fn listed(commands: &palette::Commands, pressed: &Pressed) -> Vec<Command> {
    let menu = |tags: &str| {
        let first = tags.split(' ').next().unwrap_or_default();
        first.trim_start_matches('#').to_string()
    };
    let front = commands.front.iter().map(|f| Command {
        name: f.item.value.clone(),
        words: f.item.text.clone(),
        menu: menu(&f.item.tags),
        key: None,
        written: in_app(&f.item.key, pressed.meta),
        hidden: f.hidden,
    });
    let entries = commands.entries.iter().map(|e| {
        let keys = e.keys.iter().find_map(|k| pressed.sequence(k));
        let keys = keys.unwrap_or_default();
        Command {
            name: e.action.name(),
            words: e.words.clone(),
            menu: menu(&e.tags),
            key: match keys[..] {
                [key] => Some(key),
                _ => None,
            },
            written: keys
                .iter()
                .map(|k| marks(k, pressed.meta))
                .collect::<Vec<_>>()
                .join(" "),
            hidden: e.hidden,
        }
    });
    front.chain(entries).collect()
}

/// An app's own key in the Mac's marks, but for a plain character, or keys
/// typed one after another (`dd`), which are as the app says them.
fn in_app(key: &str, meta: Meta) -> String {
    let marked = |k: &str| {
        let notation = k.replace("Ctrl-", "C-").replace("Shift-", "S-");
        match Key::parse(&notation) {
            Some(key) if !(key.mods.is_empty() && matches!(key.code, KeyCode::Char(_))) => {
                marks(&key, meta)
            }
            _ => k.to_string(),
        }
    };
    key.split(' ').map(marked).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::keys::Bindings;

    #[test]
    fn every_command_is_listed_under_its_first_tag_with_its_key() {
        let mut bindings = Bindings::default();
        bindings.apply(&serde_json::json!({ "root": { "M-d": null, "M-x": "diff" } }));
        let entries = palette::entries(&bindings, false, true, &[]);
        let names: Vec<String> = entries.iter().map(|e| e.action.name()).collect();
        let commands = palette::Commands {
            front: Vec::new(),
            entries,
        };
        let list = listed(&commands, &Pressed::new(&bindings, Meta::Cmd));
        assert_eq!(
            names,
            list.iter().map(|c| c.name.clone()).collect::<Vec<_>>()
        );
        let one = |name: &str| list.iter().find(|c| c.name == name).unwrap();
        let claude = one("focus-claude");
        assert_eq!(
            (claude.menu.as_str(), claude.written.as_str()),
            ("claude", "⌃⌘C")
        );
        assert_eq!(claude.key, Key::parse("C-M-c"));
        // One after the prefix is written alone, a menu showing one key.
        let detach = one("detach");
        assert_eq!((detach.key, detach.written.as_str()), (None, "⌘B D"));
        // Rebound to a key the Mac keeps.
        assert_eq!(one("diff").written, "⌃⌘X");
        assert!(one("pr-view").hidden, "GitHub is off");
        assert!(!claude.hidden);
    }

    #[test]
    fn an_apps_own_keys_are_in_the_macs_marks() {
        for (key, shown) in [
            ("Ctrl-F", "⌃F"),
            ("Tab", "⇥"),
            ("dd", "dd"),
            ("n", "n"),
            ("", ""),
        ] {
            assert_eq!(in_app(key, Meta::Cmd), shown, "{key}");
        }
    }
}

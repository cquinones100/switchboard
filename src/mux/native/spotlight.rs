//! Spotlight's index of your notes and open tabs, which the macOS app keeps
//! while Settings' `mac_spotlight` is on. The server says when: whether the
//! setting is on, as an app attaches and as it changes (off, the app removes
//! all it indexed), and that the tabs open or their names changed. The app
//! then asks for what to index: the tabs from `list`, the notes from
//! `notes-index` (src/notes/spotlight.rs), refused while the setting is
//! off, watching the notes' folder itself.

use std::path::{Path, PathBuf};

use tokio::sync::oneshot;

use super::wire::ToNative;
use crate::mux::TabId;
use crate::mux::part::Ctx;
use crate::mux::persist::Persist;
use crate::mux::proto::ServerMsg;
use crate::mux::server::{Answer, ClientId, Reply, Server};
use crate::notes::serve::{Notes, in_notes};
use crate::settings::{self, Key};

/// A tab as the app indexes it: its name and directory.
type OpenTab = (TabId, String, Option<PathBuf>);

/// What a native client was last told.
#[derive(Default)]
pub(super) struct Told {
    on: Option<bool>,
    tabs: Vec<OpenTab>,
}

impl Told {
    /// What to say now that the setting is `on` and these `tabs` are open.
    fn next(&mut self, on: bool, tabs: &[OpenTab]) -> Option<ToNative> {
        let is_news = self.on.replace(on) != Some(on);
        let are_others = self.tabs != tabs;
        if are_others {
            self.tabs = tabs.to_vec();
        }
        if is_news {
            // On, the app indexes the tabs with the notes.
            return Some(ToNative::Spotlight { on });
        }
        (on && are_others).then_some(ToNative::TabsChanged {})
    }
}

/// Tells the native clients, on the server's tick.
pub(super) fn tick(ctx: &mut dyn Ctx) {
    if ctx.clients().values().all(|c| c.native.is_none()) {
        return;
    }
    let on = settings::is_on(Key::MAC_SPOTLIGHT);
    let mut tabs = Vec::new();
    if on {
        let open = ctx.sessions().iter().flat_map(|s| &s.tabs);
        tabs.extend(open.map(|t| {
            (
                *t,
                ctx.tab_label(*t),
                ctx.tab_path(*t).map(Path::to_path_buf),
            )
        }));
    }
    for c in ctx.clients_mut().values_mut() {
        let said = c.native.as_mut().and_then(|n| n.spotlight.next(on, &tabs));
        if let Some(said) = said {
            let _ = c.tx.send(ServerMsg::Native(said));
        }
    }
}

/// `notes-index [--after path] [path...]`, read off the server's task.
pub(crate) fn notes_index(paths: Vec<String>, reply: oneshot::Sender<Answer>) {
    if !settings::is_on(Key::MAC_SPOTLIGHT) {
        let why = "notes-index: Settings' \"Notes and tabs in Spotlight\" (mac_spotlight) is off";
        let _ = reply.send(Answer::Reply(Reply::fail(why)));
        return;
    }
    tokio::task::spawn_blocking(move || {
        let dir = crate::notes::store::notes_dir();
        let (after, paths) = match paths.as_slice() {
            [flag, after, paths @ ..] if flag == "--after" => (Some(after.as_str()), paths),
            paths => (None, paths),
        };
        let index = crate::notes::spotlight::index(&dir, paths, after);
        let answer = Reply::ok(format!("{}\n", crate::util::json_compact(&index)));
        let _ = reply.send(Answer::Reply(answer));
    });
}

impl Server {
    /// `open-note <path>`, which prints `starting` where it is to be asked
    /// again in a moment: a note opened in Notes, gone to in the app while
    /// one is attached, where Spotlight's was chosen (in the workspace's
    /// window, mission control's left open), else in the terminal
    /// used last.
    pub(crate) fn cmd_open_note(&mut self, args: &[String]) -> Result<Reply, String> {
        let [path] = args else {
            return Err("usage: switchboard open-note <path>".into());
        };
        let dir = crate::notes::store::notes_dir();
        let note = crate::notes::spotlight::within(&dir, Path::new(path))
            .filter(|rel| in_notes(rel) && dir.join(rel).is_file())
            .ok_or_else(|| format!("open-note: no note {path}"))?;
        let client = self.app_or_latest("open-note")?;
        // A tab of Notes brought back starts its app in a moment; opened
        // before that, the note would get a second one.
        if self.part::<Persist>().is_restoring()
            && self.with(|notes: &mut Notes, ctx| notes.has_tab_alone(ctx))
        {
            return Ok(Reply::ok("starting\n"));
        }
        self.native_front(client, super::wire::Window::Main);
        self.leave_mission(client, move |server, client| {
            server.in_guise(client, |server| {
                server.mission_close(client);
                server.with(|notes: &mut Notes, ctx| notes.open_note(ctx, client, &note));
            });
        });
        Ok(Reply::ok(""))
    }

    /// `switch-client -a -t tab`: the tab gone to in the app while one is
    /// attached, else in the terminal used last.
    pub(crate) fn cmd_switch_app(&mut self, args: &[String]) -> Result<Reply, String> {
        let args: Vec<String> = args.iter().filter(|a| *a != "-a").cloned().collect();
        let tab = self.target_tab(&args, None)?;
        let client = self.app_or_latest("switch-client")?;
        self.native_front(client, super::wire::Window::Main);
        self.leave_mission(client, move |server, client| {
            server.in_guise(client, |server| server.mission_go(client, tab));
        });
        Ok(Reply::ok(""))
    }

    fn app_or_latest(&self, command: &str) -> Result<ClientId, String> {
        super::latest_app(&self.clients, |_| true)
            .map(|c| c.id)
            .or_else(|| self.latest_client())
            .ok_or_else(|| format!("{command}: no client is attached to show it in"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_setting_is_off_by_default_and_this_computers_own() {
        let all = settings::schema();
        let own = all
            .iter()
            .find(|o| o.key == Key::MAC_SPOTLIGHT.as_str())
            .unwrap();
        assert_eq!(own.default, serde_json::json!(false));
        assert!(settings::is_computer(Key::MAC_SPOTLIGHT));
    }

    #[test]
    fn an_app_is_told_the_setting_then_only_what_changes() {
        let mut told = Told::default();
        let tab = |name: &str| vec![(TabId(1), name.to_string(), None)];
        assert_eq!(
            told.next(false, &[]),
            Some(ToNative::Spotlight { on: false })
        );
        assert_eq!(told.next(false, &[]), None);
        let on = Some(ToNative::Spotlight { on: true });
        assert_eq!(told.next(true, &tab("a")), on);
        assert_eq!(told.next(true, &tab("a")), None);
        assert_eq!(told.next(true, &tab("b")), Some(ToNative::TabsChanged {}));
        let moved = vec![(TabId(1), "b".to_string(), Some("/b".into()))];
        assert_eq!(told.next(true, &moved), Some(ToNative::TabsChanged {}));
        assert_eq!(
            told.next(false, &[]),
            Some(ToNative::Spotlight { on: false })
        );
        assert_eq!(told.next(true, &tab("b")), on);
    }
}

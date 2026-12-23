//! Opening the palette, and what a command picked in it does, or one chosen
//! in a native client's menu bar (src/mux/native/commands.rs), which runs it
//! the same way.

use super::palette::{self, Entry};
use crate::mux::keys::Action;
use crate::mux::native::wire::ToNative;
use crate::mux::part::CtxExt as _;
use crate::mux::proto::ServerMsg;
use crate::mux::server::{ClientId, Server};

impl Server {
    /// M-p: every command, to type in and pick from; the pick runs as its
    /// key would, then is remembered, and its key's tip comes a moment later.
    /// With an app that has commands of its own in front (Notes, the PR
    /// view, the ticket view, the diff), the app is asked first on its
    /// socket, off the server's task, for what it offers where it is (and
    /// Notes for the note it shows), listed ahead of the rest
    /// (`palette::front_entries`); with no answer, they are left out. A native
    /// client is told to open its own.
    pub fn open_palette(&mut self, client: ClientId) {
        if self.is_native(client) {
            if let Some(c) = self.clients.get(&client) {
                let _ = c.tx.send(ServerMsg::Native(ToNative::Palette {}));
            }
            return;
        }
        let in_front = self
            .app_in_front(client)
            .filter(|_| tokio::runtime::Handle::try_current().is_ok());
        let Some((app, socket)) = in_front else {
            self.open_palette_with(client, None);
            return;
        };
        self.off_task(
            client,
            move || palette::ask(app, &socket),
            |server, client, front| server.open_palette_with(client, front),
        );
    }

    /// Runs a command of the app in front's, picked in the palette or a
    /// native client's menu bar, the app answering on `socket`.
    pub(crate) fn run_front(
        &mut self,
        client: ClientId,
        pick: &palette::FrontPick,
        socket: Option<&std::path::Path>,
    ) {
        match pick {
            palette::FrontPick::WorkNote(note) => {
                self.with(|this: &mut crate::work::serve::StartWork, ctx| {
                    this.note(ctx, client, note.clone())
                })
            }
            palette::FrontPick::Run(name) => {
                if let Some(socket) = socket {
                    crate::notes::serve::tell_at(socket.to_path_buf(), format!("run {name}"))
                }
            }
            palette::FrontPick::Act(action) => self.act(client, action.clone()),
        }
    }

    /// Runs a command picked in the palette or a native client's menu bar.
    pub(crate) fn run_entry(&mut self, client: ClientId, entry: &Entry) {
        // Over mission control, a pick that isn't one of its views runs
        // in the pane it was opened over, once it has closed; one that
        // reads the view in front keeps it while a view is.
        let reads_the_view = matches!(&entry.action, Action::Part(c) if crate::mux::part::command(c).is_some_and(|(_, c)| c.reads_view))
            && crate::views::Views::shown_in_mission(self, client);
        let action = entry.action.clone();
        let run = move |server: &mut Server, client| {
            let again = action.clone();
            server.reopens_with(
                client,
                std::sync::Arc::new(move |s, c| s.act(c, again.clone())),
            );
            server.act(client, action);
        };
        let closes = !entry.action.in_mission() && !reads_the_view;
        if self.mission_in_front(client) {
            // Over a box there holding what isn't saved, any command waits
            // on its question, since what it opens may close mission
            // control later; in a terminal that box has the keys.
            let boxes = self.clients.get(&client).map(|c| &c.overlays.layers);
            let holds = boxes.is_some_and(|l| l.iter().any(|l| l.overlay.unsaved()));
            return self.leave_mission(client, move |server, client| {
                if closes {
                    server.mission_close(client);
                } else if holds {
                    server.close_over_mission(client);
                }
                run(server, client);
            });
        }
        run(self, client);
    }
}

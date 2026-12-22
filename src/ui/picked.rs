//! What a command picked in the palette does, or one chosen in a native
//! client's menu bar (src/mux/native/commands.rs), which runs it the same
//! way.

use super::palette::{self, Entry};
use crate::mux::server::{ClientId, Server};

impl Server {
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
        self.part_mut::<crate::usage::Usage>().count_pick(entry);
        // Over mission control, a pick that isn't one of its views runs
        // in the pane it was opened over, once it has closed; one that
        // reads the view in front keeps it while a view is.
        let reads_the_view = matches!(&entry.action, crate::mux::keys::Action::Part(c) if crate::mux::part::command(c).is_some_and(|(_, c)| c.reads_view))
            && crate::views::Views::shown_in_mission(self, client);
        if self.mission_in_front(client) && !entry.action.in_mission() && !reads_the_view {
            self.mission_close(client);
        }
        let action = entry.action.clone();
        self.reopens_with(
            client,
            std::sync::Arc::new(move |s, c| s.act(c, action.clone())),
        );
        self.act(client, entry.action.clone());
    }
}

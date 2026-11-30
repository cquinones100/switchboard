//! The server's side of your files' repository (src/files): what `follow`
//! found said through `Server::say`, leak-check's finds asked about before
//! a push, and M-p's "Sync your Switchboard files now". The question is a
//! yes/no box on the client used last, the finds listed under it; it waits
//! for a terminal to be attached, and an answer is kept for the commits it
//! was asked about, so the same finds aren't asked about twice.

use super::FilesEvent;
use crate::mux::part::{Ctx, CtxExt, Part};
use crate::mux::server::ClientId;
use crate::ui::Confirm;

/// What the server keeps for your files' repository.
#[derive(Default)]
pub struct Files {
    /// leak-check's finds waiting to be asked about, with their tip.
    waiting: Option<(String, Vec<String>)>,
}

/// The commands in M-p.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    /// "Sync your Switchboard files now": pull, then push what waits.
    SyncNow,
}

impl Command {
    pub const ALL: [Command; 1] = [Command::SyncNow];

    /// Its name in keys.json.
    pub fn name(self) -> &'static str {
        match self {
            Command::SyncNow => "sync-your-files",
        }
    }

    pub fn parse(name: &str) -> Option<Command> {
        Command::ALL.into_iter().find(|c| c.name() == name)
    }

    pub fn about(self) -> &'static str {
        match self {
            Command::SyncNow => {
                "Sync your Switchboard files now: pull their git repository, then push what changed here"
            }
        }
    }

    /// More on what it does than `about`, for the palette's preview.
    pub fn detail(self) -> &'static str {
        match self {
            Command::SyncNow => {
                "With Settings' \"Your files from a git repository\" on and files.json naming one, your files are pulled every ten minutes and pushed as they change; this does both now and says how it went, after bringing the clone up to date by hand, say."
            }
        }
    }

    pub fn tags(self) -> &'static [&'static str] {
        match self {
            Command::SyncNow => &["switchboard", "settings", "git"],
        }
    }
}

impl Part for Files {
    /// Its commands, for the palette and keys.json (`mux::keys::Action`).
    fn commands(&self) -> Vec<crate::mux::keys::Action> {
        Command::ALL
            .into_iter()
            .map(crate::mux::keys::Action::Files)
            .collect()
    }

    fn run(
        &mut self,
        _ctx: &mut dyn Ctx,
        client: crate::mux::server::ClientId,
        action: crate::mux::keys::Action,
        _pane: Option<crate::mux::PaneId>,
    ) {
        if let crate::mux::keys::Action::Files(command) = action {
            self.command(client, command);
        }
    }

    fn name(&self) -> &'static str {
        "your files"
    }

    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        self.tick(ctx);
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<FilesEvent>() {
            self.event(ctx, *event);
        }
    }
}

impl Files {
    /// What a look at your files' repository found.
    fn event(&mut self, ctx: &mut dyn Ctx, event: FilesEvent) {
        match event {
            FilesEvent::Said(text) => ctx.say(None, &text),
            FilesEvent::Found { tip, hits } => {
                self.waiting = Some((tip, hits));
                self.ask(ctx);
            }
        }
    }

    /// On the server's tick: a question still waiting for a terminal.
    fn tick(&mut self, ctx: &mut dyn Ctx) {
        if self.waiting.is_some() {
            self.ask(ctx);
        }
    }

    /// Asks whether to push what leak-check found something in. No leaves
    /// the commits in the clone, unpushed.
    fn ask(&mut self, ctx: &mut dyn Ctx) {
        let Some(client) = ctx.latest_client() else {
            return;
        };
        let Some((tip, hits)) = self.waiting.take() else {
            return;
        };
        let count = hits.len();
        let question = Confirm::new(format!(
            "Push your Switchboard files? leak-check found {count} {} in them",
            if count == 1 { "thing" } else { "things" }
        ))
        .list(hits);
        ctx.ask(client, question, move |ctx: &mut dyn Ctx, client, yes| {
            super::answer(&tip, yes);
            if !yes {
                ctx.say(
                    Some(client),
                    &format!(
                        "Not pushed: the change stays committed in {}",
                        crate::paths::tilde(super::clone_dir())
                    ),
                );
            }
        });
    }

    pub fn command(&mut self, _client: ClientId, command: Command) {
        match command {
            Command::SyncNow => super::sync_now(),
        }
    }
}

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

/// The names of its commands, as keys.json binds them.
pub mod commands {
    pub const SYNC_YOUR_FILES: &str = "sync-your-files";
}

/// Its commands, for the palette and keys.json, each with its key by
/// default.
pub fn manifest() -> switchboard_plugin_api::Manifest {
    use commands::*;
    switchboard_plugin_api::Manifest::new("files", "")
        .palette(
            SYNC_YOUR_FILES,
            "Sync your Switchboard files now: pull their git repository, then push what changed here",
            "With Settings' \"Your files from a git repository\" on and files.json naming one, your files are pulled every ten minutes and pushed as they change; this does both now and says how it went, after bringing the clone up to date by hand, say.",
            &["switchboard", "settings", "git"],
            None,
        )
}

impl Part for Files {
    fn manifest() -> switchboard_plugin_api::Manifest {
        manifest()
    }

    fn run(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        name: &str,
        _: Option<crate::mux::PaneId>,
    ) {
        if name == commands::SYNC_YOUR_FILES {
            super::sync_now(client, ctx.answers(client));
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
            self.event(ctx, *event, None);
        }
    }
}

impl Files {
    /// What a look at your files' repository found.
    fn event(&mut self, ctx: &mut dyn Ctx, event: FilesEvent, asked: Option<ClientId>) {
        match event {
            FilesEvent::Asked(client, event) => {
                let asked = ctx.clients().contains_key(&client).then_some(client);
                self.event(ctx, *event, asked);
            }
            FilesEvent::Said(text) => ctx.say(asked, &text),
            FilesEvent::Found { tip, hits } => {
                self.waiting = Some((tip, hits));
                self.ask(ctx, asked);
            }
        }
    }

    /// On the server's tick: a question still waiting for a terminal.
    fn tick(&mut self, ctx: &mut dyn Ctx) {
        if self.waiting.is_some() {
            self.ask(ctx, None);
        }
    }

    /// Asks whether to push what leak-check found something in. No leaves
    /// the commits in the clone, unpushed.
    fn ask(&mut self, ctx: &mut dyn Ctx, asked: Option<ClientId>) {
        let Some(client) = asked.or_else(|| ctx.latest_client()) else {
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
            super::answer(&tip, yes, client, ctx.answers(client));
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
}

//! M-p's "Restart Switchboard on the latest main" and `switchboard upgrade
//! --latest` as they are asked for, before the build and the restart
//! (src/mux/upgrade.rs): what the command sends the server, and what stops
//! either first. When the default branch's full tests last failed
//! (src/merge_queue/full.rs), the key asks before going on, and the
//! command, which can't be asked, refuses but with `--anyway`.

use tokio::sync::oneshot;

use super::Upgrade;
use crate::mux::server::{Answer, ClientId, Reply, Server};

/// What `switchboard upgrade --latest` sends the server: a command of
/// its own, so a server from before it answers that it has no such
/// command, rather than taking it for a plain `upgrade` and restarting
/// on the binary on disk with nothing built.
pub const LATEST_COMMAND: &str = "upgrade-latest";

/// The arguments the binary sends the server for `args`:
/// `upgrade --latest` as `LATEST_COMMAND`, with its `--anyway`, anything
/// else as it is.
pub fn on_the_wire(args: Vec<String>) -> Vec<String> {
    match args.as_slice() {
        [upgrade, latest] if upgrade == "upgrade" && latest == "--latest" => {
            vec![LATEST_COMMAND.to_string()]
        }
        [upgrade, latest, anyway]
            if upgrade == "upgrade" && latest == "--latest" && anyway == ANYWAY =>
        {
            vec![LATEST_COMMAND.to_string(), ANYWAY.to_string()]
        }
        _ => args,
    }
}

/// Whether a command asks for M-p's build first (`switchboard upgrade
/// --latest`, sent as `LATEST_COMMAND`).
pub fn asks_latest(args: &[String]) -> bool {
    args.first().is_some_and(|a| a == LATEST_COMMAND)
}

/// `upgrade --latest`'s flag to go on though the default branch's last
/// full tests failed.
pub const ANYWAY: &str = "--anyway";

/// The default branch's failed full tests, in the clone the restart would
/// build (src/merge_queue/full.rs): what M-p's restart asks about.
fn full_tests_failed() -> Option<String> {
    if crate::demo::running() {
        return None;
    }
    let checkout = crate::mux::latest::checkout().filter(|c| c.main_clone)?;
    let broken = crate::merge_queue::full::broken_at(&checkout.dir)?;
    Some(format!(
        "The last full tests of the latest main failed ({}): {}.",
        crate::merge_queue::full::named(&broken.names),
        broken.url
    ))
}

/// What `switchboard upgrade --latest` says outside Switchboard's clone.
pub const LATEST_ONLY_IN_CLONE: &str = "switchboard upgrade --latest is for developing Switchboard: it builds Switchboard's own clone, and this build wasn't made from one.";

impl Server {
    /// M-p's "Restart Switchboard on the latest main": builds the
    /// checkout first, off the server's task (src/mux/latest.rs), then
    /// restarts as `switchboard upgrade` does, only when the binary on disk
    /// is a new one. Asks first when the default branch's full tests last
    /// failed.
    pub fn latest_asked(&mut self, client: ClientId) {
        let u = self.part::<Upgrade>();
        let under_way = u.pending.is_some() || u.handing || u.building;
        let Some(failed) = full_tests_failed().filter(|_| !under_way) else {
            self.latest_build(Some(client), None);
            return;
        };
        let question = crate::ui::confirm::Confirm::new(format!("{failed} Restart on it anyway?"));
        self.ask(client, question, |server, client, yes| {
            if yes {
                server.latest_build(Some(client), None);
            }
        });
    }

    /// `switchboard upgrade --latest`: M-p's restart, for a command that
    /// waits on it, only where M-p offers it (a build made from
    /// Switchboard's clone). It is answered with the line the new build
    /// says once it has taken over, or here with why nothing restarted:
    /// among them the default branch's full tests having failed, which only
    /// `--anyway` (`anyway`) goes past, since a command can't be asked.
    pub fn latest_command(&mut self, asker: oneshot::Sender<Answer>, args: &[String]) {
        let anyway = args.iter().any(|a| a == ANYWAY);
        if !crate::dev::build_is_from_clone() {
            let _ = asker.send(Answer::Reply(Reply::fail(LATEST_ONLY_IN_CLONE.to_string())));
            return;
        }
        if let Some(failed) = full_tests_failed().filter(|_| !anyway) {
            let refused = format!(
                "{failed} Nothing was built or restarted: switchboard upgrade --latest {ANYWAY} goes on."
            );
            let _ = asker.send(Answer::Reply(Reply::fail(refused)));
            return;
        }
        self.latest_build(None, Some(asker));
    }
}

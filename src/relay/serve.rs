//! The server's side of the relay (tmux/slack-relay-open.sh): M-S opens the
//! relay in a tab of its own, or goes to that tab if it is already running,
//! and the palette's "Stop the Slack relay" stops it. Each runs
//! `switchboard slack-relay start|stop --say` in the background, which
//! reaches the server back over its socket, as the binding's script ran
//! `slack-relay` and said what went wrong in a box (say.sh); the server
//! never waits on it.

use crate::mux::PaneId;
use crate::mux::keys::Action;
use crate::mux::part::{Ctx, Part};
use crate::mux::server::ClientId;

/// The relay's part of the server: its commands.
pub struct Relay;

impl Part for Relay {
    fn name(&self) -> &'static str {
        "relay"
    }

    fn commands(&self) -> Vec<Action> {
        Command::ALL.into_iter().map(Action::Relay).collect()
    }

    fn run(
        &mut self,
        _ctx: &mut dyn Ctx,
        _client: ClientId,
        action: Action,
        _pane: Option<PaneId>,
    ) {
        if let Action::Relay(command) = action {
            slack_relay(command == Command::Start);
        }
    }

    fn stateless() -> Option<Self> {
        Some(Relay)
    }
}

/// The relay's commands for the palette, `Action::Relay`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    /// The Slack relay in a tab of its own, or its tab (M-S).
    Start,
    /// Stop the Slack relay.
    Stop,
}

impl Command {
    pub const ALL: [Command; 2] = [Command::Start, Command::Stop];

    /// Its name in keys.json.
    pub fn name(self) -> &'static str {
        match self {
            Command::Start => "slack-relay",
            Command::Stop => "stop-slack-relay",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Command::Start => "Open the Slack relay in its own tab",
            Command::Stop => "Stop the Slack relay",
        }
    }

    /// More on what it does, for the palette's preview.
    pub fn detail(self) -> &'static str {
        match self {
            Command::Start => {
                "Each Claude tab gets a thread in the Slack app's DM: what you reply there is typed into the tab, and the relay posts back when it finishes or waits on you."
            }
            Command::Stop => {
                "Runs switchboard slack-relay stop, which says when it has stopped; Slack hears nothing more from the tabs until it starts again."
            }
        }
    }

    pub fn tags(self) -> &'static [&'static str] {
        &["slack", "relay", "remote"]
    }

    /// Its key by default.
    pub fn key(self) -> Option<&'static str> {
        match self {
            Command::Start => Some("M-S"),
            Command::Stop => None,
        }
    }
}

/// M-S (`start`), or stopping the relay from the palette.
pub fn slack_relay(start: bool) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if tokio::runtime::Handle::try_current().is_err() {
        return;
    }
    let socket = crate::mux::socket::socket_path();
    let spawned = tokio::process::Command::new(exe)
        .args(["slack-relay", if start { "start" } else { "stop" }, "--say"])
        .env("SWITCHBOARD", socket)
        .env_remove("SWITCHBOARD_PANE")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = spawned {
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
    }
}

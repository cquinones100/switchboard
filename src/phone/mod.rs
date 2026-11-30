//! The phone app: `switchboard phone`, a web app for answering and
//! messaging your Claude tabs from your phone, served from this binary on
//! your tailnet alone. The server's side is `serve`, the commands it asks
//! over the socket.
#[cfg(feature = "net")]
pub mod build;
pub mod cli;
pub mod config;
pub mod drawer;
pub mod guard;
pub mod identity;
pub mod images;
pub mod log;
pub mod looks;
pub mod mission;
pub mod pairing;
#[cfg(feature = "net")]
pub mod preview;
#[cfg(feature = "net")]
pub mod push;
pub mod serve;
pub mod tab_views;
pub mod tailnet;
pub mod tap;
pub mod turns;
pub mod views;
#[cfg(feature = "net")]
pub mod web;

/// The phone app's commands for the palette, `mux::keys::Action::Phone`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Command {
    /// The phone app in a tab of its own, or its tab.
    Start,
    /// Stop the phone app.
    Stop,
    /// A test notification pushed to each phone.
    TestPush,
}

impl Command {
    pub const ALL: [Command; 3] = [Command::Start, Command::Stop, Command::TestPush];

    /// Its name in keys.json.
    pub fn name(self) -> &'static str {
        match self {
            Command::Start => "phone-app",
            Command::Stop => "stop-phone-app",
            Command::TestPush => "test-phone-push",
        }
    }

    pub fn about(self) -> &'static str {
        match self {
            Command::Start => "Open the phone app in its own tab",
            Command::Stop => "Stop the phone app",
            Command::TestPush => "Send a test notification to my phone",
        }
    }

    /// More on what it does, for the palette's preview.
    pub fn detail(self) -> &'static str {
        match self {
            Command::Start => {
                "Serves the phone app on your tailnet alone, for answering, messaging, reminding you of, pinning, stopping, closing and opening your Claude tabs from the phones phone.json lists; needs Tailscale and Settings' Phone app on."
            }
            Command::Stop => {
                "Runs switchboard phone stop: your phone reaches nothing until it starts again."
            }
            Command::TestPush => {
                "Runs switchboard phone test: one push to each phone that turned notifications on in the app, and says what each push service answered, as phone.log keeps it."
            }
        }
    }

    pub fn tags(self) -> &'static [&'static str] {
        match self {
            Command::Start | Command::Stop => &["phone", "remote", "tailscale"],
            Command::TestPush => &["phone", "remote", "notifications", "push"],
        }
    }

    /// The `switchboard phone` subcommand it runs.
    pub(crate) fn run(self) {
        serve::app(match self {
            Command::Start => "start",
            Command::Stop => "stop",
            Command::TestPush => "test",
        });
    }
}

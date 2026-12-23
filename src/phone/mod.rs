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
#[cfg(test)]
mod in_protocol;
pub mod log;
pub mod looks;
pub mod mission;
pub mod pairing;
#[cfg(feature = "net")]
pub mod preview;
#[cfg(feature = "net")]
pub mod push;
pub mod serve;
pub mod tab_reads;
pub mod tab_views;
pub mod tailnet;
pub mod tap;
pub mod turns;
pub mod views;
#[cfg(feature = "net")]
pub mod web;

/// The names of its commands, as keys.json binds them.
pub mod commands {
    pub const PHONE_APP: &str = "phone-app";
    pub const STOP_PHONE_APP: &str = "stop-phone-app";
    pub const TEST_PHONE_PUSH: &str = "test-phone-push";
}

/// Its commands, for the palette and keys.json, each with its key by
/// default.
pub fn manifest() -> switchboard_plugin_api::Manifest {
    use commands::*;
    switchboard_plugin_api::Manifest::new("phone", "")
        .palette(
            PHONE_APP,
            "Open the phone app in its own tab",
            "Serves the phone app on your tailnet alone, for answering, messaging, reminding you of, pinning, stopping, closing and opening your Claude tabs, and pressing keys in a tab's screen, from the phones phone.json lists; needs Tailscale and Settings' Phone app on.",
            &["phone", "remote", "tailscale"],
            None,
        )
        .palette(
            STOP_PHONE_APP,
            "Stop the phone app",
            "Runs switchboard phone stop: your phone reaches nothing until it starts again.",
            &["phone", "remote", "tailscale"],
            None,
        )
        .palette(
            TEST_PHONE_PUSH,
            "Send a test notification to my phone",
            "Runs switchboard phone test: one push to each phone that turned notifications on in the app, and says what each push service answered, as phone.log keeps it.",
            &["phone", "remote", "notifications", "push"],
            None,
        )
}

//! The Slack view's messages as they're posted: Socket Mode for an app of
//! your own, with its app-level token (`xapp-`, scope `connections:write`)
//! stored beside its user token by `switchboard setup slack-user`, and the
//! app subscribed on your behalf to `message.channels`, `message.groups`,
//! `message.im`, `message.mpim` and `reaction_added`. New with the Rust
//! version, with no tmux-version file behind it.
//!
//! The socket is `integrations::slack_socket::socket_loop`, which
//! acknowledges each envelope and reconnects with backoff; the app is
//! yours, and what it brings only fills the view, never controls anything,
//! so no rule about who may ask what is needed. Each `message` event is read as the look's
//! search reads a result (`slack_api::found_of_event`, with your user token
//! for people's and channels' names) and sorted and added as a look's would
//! be (`slack_look::take_live`), without marking a look, so the scheduled
//! look still reads from where it last did. Only an event Slack delivered
//! for your sign-in's member, in its workspace, is taken.
//!
//! A `reaction_added` someone else made to a message of yours, while
//! Settings' `slack_reactions` is on, is read with the message it is on
//! (`slack_api::reaction_of_event`) and added to the view as an item of
//! its own, which notifies as a message does; one made while the
//! connection is down is never looked for. Once the connection is up, it
//! asks Slack whether the sign-in has `reactions:read`
//! (`slack_api::reactions_readable`), which the view says to add.
//!
//! The server holds the connection while `wanted` says so (Settings'
//! `slack_live`, with "Slack without a tab" and "Read Slack through your own
//! token" on, and a sign-in with an app-level token) while you're at the
//! computer, closing it while you're away as the lookups pause. Once a
//! message for you has come through it, the scheduled look runs only every
//! `CATCH_UP_MS`, as a catch-up; when it is down the look keeps its
//! schedule and the view says why.

use std::sync::atomic::{AtomicI64, Ordering};

use serde_json::{Value, json};

use super::{Dirs, slack_api, slack_look, slack_user};
use crate::integrations::slack_socket::{Envelope, Socket, socket_loop};
use crate::settings::{self, Key};
use crate::util;

/// The secret the app-level token is stored as, and the variable read
/// before it.
pub const APP_TOKEN_SERVICE: &str = "slack-app-token";
pub const APP_TOKEN_ENV: &str = "SWITCHBOARD_SLACK_APP_TOKEN";
/// How often the look runs while the connection is up.
pub const CATCH_UP_MS: i64 = 10 * 60_000;
/// Until when Slack asked the name lookups to wait, for the server's life,
/// so a connection opened again still waits.
static WAIT_UNTIL: AtomicI64 = AtomicI64::new(0);
/// Who holds the connection, in the request audit.
const SOURCE: &str = "Slack view: live";

/// The app-level token: `SWITCHBOARD_SLACK_APP_TOKEN`, else the stored
/// secret. It asks the Keychain, a process, so never on the server's task.
pub fn app_token() -> Option<String> {
    std::env::var(APP_TOKEN_ENV)
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .or_else(|| crate::platform::users_secret(APP_TOKEN_SERVICE))
}

/// Whether the server should hold the connection: the Slack view and
/// Settings' `slack_live`, `slack_background` and `slack_token_reads` on, and a sign-in that
/// stored an app-level token. Reads a small file, as the look's schedule
/// does on the tick.
pub fn wanted(state: &std::path::Path) -> bool {
    [
        Key::VIEW_SLACK,
        Key::SLACK_LIVE,
        Key::SLACK_BACKGROUND,
        Key::SLACK_TOKEN_READS,
    ]
    .into_iter()
    .all(settings::is_on)
        && slack_user::signed_in(state).is_some_and(|who| who.live)
}

/// What the connection tells the server.
#[derive(Debug)]
pub enum Live {
    /// Connected: the look can run as a catch-up only.
    Up,
    /// Failed or dropped, and why; it is opened again by itself.
    Down(String),
    /// A message taken: how many items it added to the view, or why it
    /// couldn't be read.
    Took(Result<usize, String>),
    /// Slack refused a read for its rate limit and asked to wait until then
    /// (milliseconds), which the look waits too.
    Wait(i64),
}

/// Holds the connection until the task is ended, telling `send` what
/// happens. Ends at once, after saying why, when no app-level token can be
/// read.
pub async fn run(dirs: Dirs, send: impl Fn(Live) + Send + Sync + 'static) {
    let token = tokio::task::spawn_blocking(app_token).await.ok().flatten();
    let Some(app) = token else {
        send(Live::Down(format!(
            "no app-level token is stored: run {}",
            slack_user::SETUP
        )));
        return;
    };
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
    let socket = async {
        socket_loop(
            &app,
            SOURCE,
            || false,
            |_| false,
            move |news| {
                let _ = tx.send(news);
            },
        )
        .await;
    };
    let take = async {
        while let Some(news) = rx.recv().await {
            match news {
                Socket::Envelope(Envelope::Hello) => {
                    send(Live::Up);
                    // Asked beside the messages, which it never holds up.
                    if settings::is_on(Key::SLACK_REACTIONS) {
                        let state = dirs.state.clone();
                        tokio::spawn(async move {
                            let client = slack_api::client(&state).await;
                            if let Some(client) = slack_api::usable(&state, client) {
                                slack_api::reactions_readable(&state, &client, SOURCE).await;
                            }
                        });
                    }
                }
                Socket::Envelope(Envelope::Event {
                    event,
                    team,
                    authorized,
                    ..
                }) => {
                    let waited = WAIT_UNTIL.load(Ordering::SeqCst);
                    let took = take(&dirs, &event, team.as_deref(), authorized).await;
                    // The wait first, so the look it starts waits too.
                    let wait_until = WAIT_UNTIL.load(Ordering::SeqCst);
                    if wait_until != waited {
                        send(Live::Wait(wait_until));
                    }
                    if let Some(took) = took {
                        send(Live::Took(took));
                    }
                }
                Socket::Dropped { why, retry_in_ms } => send(Live::Down(format!(
                    "{why}; trying again in {}s",
                    retry_in_ms / 1000
                ))),
                Socket::Envelope(_) => {}
            }
        }
    };
    tokio::join!(socket, take);
}

/// One event read and added to the view: `None` for one left out before
/// anything was read.
async fn take(
    dirs: &Dirs,
    event: &Value,
    team: Option<&str>,
    authorized: Option<(String, String)>,
) -> Option<Result<usize, String>> {
    let who = slack_user::signed_in(&dirs.state)?;
    // Delivered for you, in your workspace: not for your app's bot, nor for
    // someone else who installed it, nor in another workspace.
    let yours = authorized.is_some_and(|(t, u)| t == who.team && u == who.user);
    if !yours || who.team.is_empty() || team.is_some_and(|t| t != who.team) {
        return None;
    }
    // Only what the view would show is read further, and nothing while
    // Slack asked to wait: the look catches up on that.
    let now = util::now_ms();
    let reaction = event.get("type").and_then(Value::as_str) == Some("reaction_added");
    if reaction {
        if !reaction_wanted(&who, event) {
            return None;
        }
    } else if !slack_look::would_show(dirs, &who.user, event, now) {
        return None;
    }
    // The look's own wait is for its search, which a reaction never asks,
    // and a reaction no look brings back.
    let look_waits = if reaction {
        0
    } else {
        slack_api::look_slowed(&dirs.state).unwrap_or(0)
    };
    if now < WAIT_UNTIL.load(Ordering::SeqCst).max(look_waits) {
        return Some(Err("Slack asked to wait".to_string()));
    }
    let Some(client) = slack_api::usable(&dirs.state, slack_api::client(&dirs.state).await) else {
        return Some(Err("your Slack sign-in couldn't be read".to_string()));
    };
    if reaction {
        return match slack_api::reaction_of_event(&client, event, &who, SOURCE).await {
            Ok(Some(item)) => Some({
                // As `take_live` does: a look saves the same file.
                let _saving = super::slack::saving();
                super::slack::add(&dirs.state, &json!({ "items": [item] }), util::now_ms())
                    .map(|_| 1)
                    .map_err(|e| e.to_string())
            }),
            Ok(None) => None,
            Err(why) => {
                if let Some(wait) = slack_user::retry_after_ms(&why) {
                    WAIT_UNTIL.store(util::now_ms().saturating_add(wait), Ordering::SeqCst);
                }
                Some(Err(why))
            }
        };
    }
    let found = match slack_api::found_of_event(&client, event, &who, SOURCE).await {
        Ok(Some(found)) => found,
        Ok(None) => return None,
        Err(why) => {
            if let Some(wait) = slack_user::retry_after_ms(&why) {
                WAIT_UNTIL.store(util::now_ms().saturating_add(wait), Ordering::SeqCst);
            }
            return Some(Err(why));
        }
    };
    Some(slack_look::take_live(dirs, &who.user, found, util::now_ms()).map_err(|e| e.to_string()))
}

/// Whether a `reaction_added` is one to read: Settings' `slack_reactions`
/// on, and someone else reacting to a message of yours.
fn reaction_wanted(who: &slack_user::SignIn, event: &Value) -> bool {
    let text = |p: &str| event.pointer(p).and_then(Value::as_str).unwrap_or("");
    settings::is_on(Key::SLACK_REACTIONS)
        && text("/item/type") == "message"
        && !who.user.is_empty()
        && text("/item_user") == who.user
        && !text("/user").is_empty()
        && text("/user") != who.user
}

//! Socket Mode, Slack's events sent down a WebSocket to an app that opened
//! one with its app-level token (`xapp-`): the connection, its envelopes
//! acknowledged before anything else, its reconnecting with backoff, and the
//! pings that notice a connection the network dropped. Shared by the Slack
//! relay (`relay::http::socket_mode`) and the Slack view's live messages
//! (`day::slack_live`), each with an app and token of its own, so the view
//! has it in a build without the relay. What an envelope may do is each
//! holder's to decide: nothing here acts on one.

use serde_json::{Value, json};

#[cfg(feature = "net")]
use super::slack::{Client, Send};

/// The secret the Slack relay's app-level token is stored as, which the
/// Slack view's live messages refuse, since two connections for one app
/// would split its events.
pub const RELAY_APP_TOKEN_SERVICE: &str = "slack-relay-app-token";

/// Waits after each failed connection in a row.
pub const RECONNECT_DELAYS_MS: [u64; 5] = [1_000, 2_000, 5_000, 10_000, 30_000];

/// What an envelope from Socket Mode asks of the app holding it. Each one carrying
/// an `envelope_id` is acknowledged before anything else, or Slack sends it
/// again after three seconds.
#[derive(Clone, Debug, PartialEq)]
pub enum Envelope {
    /// Connected: catch up on what was sent while the socket was down.
    Hello,
    /// Slack asks the app to reconnect.
    Disconnect,
    /// An event, with its workspace and app, and the workspace and member
    /// Slack delivered it for (its authorization that isn't a bot's).
    Event {
        event: Value,
        team: Option<String>,
        app: Option<String>,
        authorized: Option<(String, String)>,
    },
    /// A button pressed or a form sent.
    Interactive(Value),
    Other,
}

/// An envelope's acknowledgement, if it needs one, and what it asks.
pub fn envelope(text: &str) -> Option<(Option<String>, Envelope)> {
    let v: Value = serde_json::from_str(text).ok()?;
    let ack = v
        .get("envelope_id")
        .and_then(Value::as_str)
        .map(|id| crate::util::json_compact(&json!({ "envelope_id": id })));
    let kind = v.get("type").and_then(Value::as_str).unwrap_or_default();
    let what = match kind {
        "hello" => Envelope::Hello,
        "disconnect" => Envelope::Disconnect,
        "events_api" => match v.pointer("/payload/event") {
            Some(event) if !event.is_null() => Envelope::Event {
                event: event.clone(),
                team: v
                    .pointer("/payload/team_id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                app: v
                    .pointer("/payload/api_app_id")
                    .and_then(Value::as_str)
                    .map(str::to_string),
                authorized: v
                    .pointer("/payload/authorizations")
                    .and_then(Value::as_array)
                    .and_then(|list| {
                        list.iter()
                            .find(|a| a.get("is_bot") != Some(&Value::Bool(true)))
                    })
                    .and_then(|a| {
                        let id = |k: &str| a.get(k).and_then(Value::as_str).map(str::to_string);
                        Some((id("team_id")?, id("user_id")?))
                    }),
            },
            _ => Envelope::Other,
        },
        "interactive" => Envelope::Interactive(v.get("payload").cloned().unwrap_or(Value::Null)),
        _ => Envelope::Other,
    };
    Some((ack, what))
}

/// How often a quiet Socket Mode connection is pinged; one that answers
/// nothing for twice this long is opened again.
#[cfg(feature = "net")]
const PING_EVERY: std::time::Duration = std::time::Duration::from_secs(30);

/// What a Socket Mode connection tells whoever holds it: each envelope
/// Slack sent (already acknowledged), or that the connection failed or
/// dropped, with why and how long until it is opened again.
#[derive(Clone, Debug, PartialEq)]
pub enum Socket {
    Envelope(Envelope),
    Dropped { why: String, retry_in_ms: u64 },
}

/// Socket Mode for an app's app-level token (`xapp-`): Slack sends each
/// event down the socket in an envelope, acknowledged before anything else
/// (see `envelope`) and then handed to `on`. Slack also asks the app
/// to reconnect now and then (a "disconnect"), and a dropped connection is
/// opened again, waiting longer after each failure in a row. Runs until
/// `stopping` says so, or until `refuse` says an envelope isn't this
/// connection's to take, which closes it before that envelope is
/// acknowledged, so Slack sends it again to another connection; it then
/// gives `true`. `source` names who holds it in the request audit.
/// Shared by the relay (`relay::http::socket_mode`) and the Slack view's live messages
/// (`day::slack_live`), each with its own app and token.
#[cfg(feature = "net")]
pub async fn socket_loop(
    app_token: &str,
    source: &str,
    stopping: impl Fn() -> bool,
    refuse: impl Fn(&Envelope) -> bool,
    mut on: impl FnMut(Socket),
) -> bool {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message as Ws;

    let mut failures = 0usize;
    loop {
        if stopping() {
            return false;
        }
        let why = match open_socket(app_token, source).await {
            Err(e) => e.to_string(),
            Ok(url) => match tokio_tungstenite::connect_async(url.as_str()).await {
                Err(e) => format!("couldn't connect: {e}"),
                Ok((mut socket, _)) => {
                    crate::requests::count("Slack", "WebSocket", &format!("{source}: Socket Mode"));
                    // A connection that goes quiet without closing (the
                    // network gone under it) is pinged, and counts as dropped
                    // once nothing at all, a pong included, comes back.
                    let mut ping = tokio::time::interval(PING_EVERY);
                    ping.tick().await;
                    let mut heard = tokio::time::Instant::now();
                    loop {
                        let message = tokio::select! {
                            message = socket.next() => message,
                            _ = ping.tick() => {
                                if heard.elapsed() > PING_EVERY * 2 {
                                    break;
                                }
                                if socket.send(Ws::Ping(Default::default())).await.is_err() {
                                    break;
                                }
                                continue;
                            }
                        };
                        let Some(message) = message else {
                            break;
                        };
                        heard = tokio::time::Instant::now();
                        if stopping() {
                            let _ = socket.close(None).await;
                            return false;
                        }
                        let text = match message {
                            Ok(Ws::Text(t)) => t.to_string(),
                            Ok(Ws::Close(_)) | Err(_) => break,
                            Ok(_) => continue,
                        };
                        let Some((ack, what)) = envelope(&text) else {
                            continue;
                        };
                        if refuse(&what) {
                            let _ = socket.close(None).await;
                            return true;
                        }
                        if let Some(ack) = ack
                            && socket.send(Ws::text(ack)).await.is_err()
                        {
                            break;
                        }
                        let disconnect = what == Envelope::Disconnect;
                        if what == Envelope::Hello {
                            failures = 0;
                        }
                        on(Socket::Envelope(what));
                        if disconnect {
                            break;
                        }
                    }
                    "connection closed".to_string()
                }
            },
        };
        if stopping() {
            return false;
        }
        let delay = RECONNECT_DELAYS_MS[failures.min(RECONNECT_DELAYS_MS.len() - 1)];
        failures += 1;
        on(Socket::Dropped {
            why,
            retry_in_ms: delay,
        });
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
    }
}

/// The socket's address, from `apps.connections.open` with the app-level
/// token.
#[cfg(feature = "net")]
pub async fn open_socket(app_token: &str, source: &str) -> anyhow::Result<String> {
    let reply = Client::new(crate::integrations::slack::api_base(), app_token.into())
        .call(
            Send::Form,
            "apps.connections.open",
            &Value::Null,
            &format!("{source}: apps.connections.open"),
        )
        .await?;
    reply
        .get("url")
        .and_then(Value::as_str)
        .map(str::to_string)
        .ok_or_else(|| anyhow::anyhow!("apps.connections.open: no address"))
}

#[cfg(not(feature = "net"))]
pub async fn socket_loop(
    _app_token: &str,
    _source: &str,
    _stopping: impl Fn() -> bool,
    _refuse: impl Fn(&Envelope) -> bool,
    mut on: impl FnMut(Socket),
) -> bool {
    on(Socket::Dropped {
        why: "Switchboard was built without network support, so it can't reach Slack.".to_string(),
        retry_in_ms: u64::MAX,
    });
    std::future::pending::<bool>().await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn envelopes_are_acknowledged_and_read() {
        let (ack, what) = envelope(
            r#"{"envelope_id":"e1","type":"events_api","payload":{"team_id":"T1","api_app_id":"A1","event":{"type":"message"}}}"#,
        )
        .unwrap();
        assert_eq!(ack.as_deref(), Some(r#"{"envelope_id":"e1"}"#));
        assert!(matches!(what, Envelope::Event { team: Some(t), .. } if t == "T1"));
        assert_eq!(
            envelope(r#"{"type":"hello"}"#).unwrap(),
            (None, Envelope::Hello)
        );
        assert_eq!(
            envelope(r#"{"type":"disconnect"}"#).unwrap().1,
            Envelope::Disconnect
        );
        assert!(envelope("not json").is_none());
    }
}

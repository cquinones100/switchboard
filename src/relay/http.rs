//! Slack over the network (lib/slack-relay/slack.js's `apiCall`, `putFile`,
//! `getFile` and `socketMode`): the Web API and the files through
//! `integrations::slack`'s client, as the bot, and Socket Mode's WebSocket
//! with tokio-tungstenite, on rustls. Every request is counted in the
//! request audit as it is made.
//!
//! A Web API call goes out form-encoded, which every method accepts, and a
//! rate limit is waited out as Slack asks, up to three times. None of this
//! decides what may be called: `Slack::api` has already refused anything
//! that isn't for the DM before a call gets here.
//!
//! Built without the `net` feature, each of these says Switchboard can't
//! reach Slack, and Socket Mode never connects.

use anyhow::Result;
use futures_util::future::LocalBoxFuture;
use serde_json::Value;

use super::slack::Transport;
use crate::integrations::slack::{Client, Send};

/// The relay's way to Slack: the Web API at `base`, as the bot.
pub fn as_bot(base: String, bot_token: String) -> Client {
    Client {
        waits_out: 3,
        ..Client::new(base, bot_token)
    }
}

impl Transport for Client {
    fn call<'a>(&'a self, method: &'a str, params: &'a Value) -> LocalBoxFuture<'a, Result<Value>> {
        Box::pin(async move {
            let source = format!("relay: {method}");
            Ok(Client::call(self, Send::Form, method, params, &source).await?)
        })
    }

    fn put<'a>(&'a self, url: &'a str, bytes: Vec<u8>) -> LocalBoxFuture<'a, Result<()>> {
        Box::pin(self.upload(url, bytes, "relay: file upload"))
    }

    fn get<'a>(&'a self, url: &'a str) -> LocalBoxFuture<'a, Result<Vec<u8>>> {
        Box::pin(self.download(url, "relay: file download"))
    }
}

// ── Socket Mode ─────────────────────────────────────────────────────────────

/// The relay's Socket Mode: every (re)connection catches up on what was
/// sent while the socket was down. Runs until the relay stops.
#[cfg(feature = "net")]
pub async fn socket_mode(cx: super::Cx, app_token: String) {
    use crate::integrations::slack_socket::{Envelope, Socket, socket_loop};

    let stopping = || cx.life.borrow().stopping;
    socket_loop(
        &app_token,
        "relay",
        stopping,
        |_| false,
        |news| match news {
            Socket::Envelope(Envelope::Hello) => {
                cx.log("Slack: connected");
                super::run::on_connect(&cx);
            }
            Socket::Envelope(Envelope::Event {
                event, team, app, ..
            }) => super::run::on_event(&cx, event, team, app),
            Socket::Envelope(Envelope::Interactive(payload)) => {
                super::run::on_interactive(&cx, payload)
            }
            Socket::Envelope(Envelope::Disconnect | Envelope::Other) => {}
            Socket::Dropped { why, retry_in_ms } => cx.log(&format!(
                "Slack: {why}; reconnecting in {}s",
                retry_in_ms / 1000
            )),
        },
    )
    .await;
}

#[cfg(not(feature = "net"))]
pub async fn socket_mode(cx: super::Cx, _app_token: String) {
    cx.log("Slack: Switchboard was built without network support, so it can't reach Slack.");
}

#[cfg(all(test, feature = "net"))]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_api_client_form_encodes_waits_out_rate_limits_and_reports_refusals() {
        use crate::fake_http::{Fake, Reply, Service};
        // A Slack of the test's own, as strict as Slack about the token and
        // the method, answering each request with the next of these.
        let fake = Fake::canned(
            Service::Slack {
                token: "xoxb-test".into(),
            },
            vec![
                Reply::json(429, json!({ "ok": false, "error": "ratelimited" }))
                    .header("Retry-After", "1"),
                Reply::json(200, json!({ "ok": true, "ts": "1.2" })),
                Reply::json(200, json!({ "ok": false, "error": "channel_not_found" })),
            ],
        );
        let base = format!("{}/api/", fake.url);
        let https = as_bot(base, "xoxb-test".into());
        let slack = crate::relay::slack::Slack::new(Box::new(https));
        *slack.channel.borrow_mut() = Some("D1".into());
        *slack.owner.borrow_mut() = Some("U1".into());
        crate::util::block_on(async {
            let started = std::time::Instant::now();
            let sent = slack
                .api(
                    "chat.postMessage",
                    json!({ "channel": "D1", "text": "hi there" }),
                )
                .await
                .unwrap();
            assert_eq!(sent["ts"], "1.2");
            assert!(
                started.elapsed() >= std::time::Duration::from_millis(900),
                "the limit was waited out"
            );
            let refused = slack
                .api("chat.postMessage", json!({ "channel": "D1", "text": "x" }))
                .await
                .unwrap_err();
            assert_eq!(refused.to_string(), "chat.postMessage: channel_not_found");
            // Another conversation never reaches Slack at all.
            let elsewhere = slack
                .api("chat.postMessage", json!({ "channel": "C2", "text": "x" }))
                .await
                .unwrap_err();
            assert!(elsewhere.to_string().contains("only uses its DM, not C2"));
        });
        let seen = fake.seen();
        assert_eq!(
            (seen[0].method.as_str(), seen[0].path()),
            ("POST", "/api/chat.postMessage")
        );
        assert_eq!(seen[0].header("authorization"), Some("Bearer xoxb-test"));
        assert_eq!(seen[0].text(), "channel=D1&text=hi+there");
        assert_eq!(seen.len(), 3, "three requests in all, none for C2");
    }
}

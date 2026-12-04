//! Slack's Web API, the one client that calls it: the Slack app's bot
//! (photos, the user lookup by address, `switchboard notify`'s DM) and the
//! Slack view as you (`day::slack_user`, `slack_api`), each with the token
//! it acts with. Every request goes through `crate::net`, so each is
//! counted in the request audit, and only to `api_base`, which the tests
//! point at a server of their own.
//!
//! A call goes out the way its caller asks (`Send`): a GET with its
//! arguments in the query, a POST of them as JSON, or a POST of them as a
//! form (objects and arrays as JSON), which every method accepts. Slack's
//! refusal (`ok: false`) and its rate limit come back as an `Error` each
//! caller words its own way.
//!
//! The Slack app is an app of your own workspace, whose bot token is kept
//! as a secret (`BOT_TOKEN_SERVICE`, stored with `switchboard platform
//! secret-set slack-relay-bot-token -a "$USER"`, its name kept from the
//! Slack relay it once served, so a token stored then still works), and
//! whose one person is the owner `slack-relay.json` names (`load_owner`),
//! never a message. What the bot may call is `refuse`'s: reading a member
//! (`users.info`, `users.lookupByEmail`), opening its DM with the owner and
//! posting there, and nothing else.

use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;

use anyhow::bail;
use serde_json::Value;

use crate::net::{self, Audit, Body};

/// A file sent or fetched can be a video of up to 200 MB.
const FILE_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Slack's Web API, or `SWITCHBOARD_SLACK_API`, which the tests point at a
/// server of their own, ending in `/`.
pub fn api_base() -> String {
    let base = net::base_url("SWITCHBOARD_SLACK_API", "https://slack.com/api");
    format!("{base}/")
}

/// How a call's arguments go out. `JsonHere` is `Json` following no
/// redirect (`net::post_here`), for a body that must reach Slack's address
/// alone: a redirect comes back as an answer that isn't Slack's.
pub enum Send {
    Get,
    Json,
    JsonHere,
    Form,
}

/// Why a call came back without Slack's answer.
#[derive(Debug)]
pub enum Error {
    /// No answer came: the network, or a timeout.
    Unreachable {
        method: String,
        error: anyhow::Error,
    },
    /// Slack's `ok: false`, or its rate limit (status 429): its error
    /// (empty when it gave none, as for an answer that wasn't JSON), the
    /// scope it said was missing, the HTTP status and the seconds it asked
    /// to wait.
    Refused {
        method: String,
        error: String,
        needed: Option<String>,
        status: u16,
        retry_after: Option<String>,
    },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::Unreachable { method, error } => write!(f, "{method}: {error}"),
            Error::Refused { method, error, .. } if error.is_empty() => {
                write!(f, "{method}: Slack's answer wasn't JSON")
            }
            Error::Refused { method, error, .. } => write!(f, "{method}: {error}"),
        }
    }
}

impl std::error::Error for Error {}

/// Slack's Web API at `base` (ending in `/`), with `token`: the bot's
/// (`xoxb-…`), yours (`xoxp-…`) or an app's (`xapp-…`), waiting
/// out Slack's rate limit up to `waits_out` times a call, as long as it asks
/// each time (a second when it doesn't say).
#[derive(Clone)]
pub struct Client {
    pub base: String,
    pub token: String,
    pub waits_out: u32,
}

impl Client {
    pub fn new(base: String, token: String) -> Client {
        Client {
            base,
            token,
            waits_out: 0,
        }
    }

    /// One call: Slack's answer when it says `ok`, counted in the request
    /// audit under `source`.
    pub async fn call(
        &self,
        send: Send,
        method: &str,
        params: &Value,
        source: &str,
    ) -> Result<Value, Error> {
        let url = format!("{}{method}", self.base);
        let bearer = format!("Bearer {}", self.token);
        let headers = [("Authorization", bearer.as_str())];
        let audit = || audit("REST", source);
        let mut waited = 0;
        loop {
            let response = match send {
                Send::Get => {
                    let url = match form_body(params) {
                        query if query.is_empty() => url.clone(),
                        query => format!("{url}?{query}"),
                    };
                    net::get_json(&url, &headers, audit()).await
                }
                Send::Json => net::post(&url, &headers, Body::Json(params), audit()).await,
                Send::JsonHere => net::post_here(&url, &headers, Body::Json(params), audit()).await,
                Send::Form => {
                    net::post(&url, &headers, Body::Form(form_body(params)), audit()).await
                }
            }
            .map_err(|error| Error::Unreachable {
                method: method.to_string(),
                error,
            })?;
            let retry_after = response.header("Retry-After").map(|s| s.trim().to_string());
            if response.status == 429 && waited < self.waits_out {
                let wait = retry_after
                    .as_deref()
                    .and_then(|s| s.parse::<f64>().ok())
                    .filter(|s| *s > 0.0)
                    .unwrap_or(1.0);
                tokio::time::sleep(Duration::from_secs_f64(wait)).await;
                waited += 1;
                continue;
            }
            // Slack answers 200 whether it did what was asked or refused it,
            // saying which in `ok`: anything else (a gateway's status, a body
            // without `ok: false`) isn't its answer, so names no error.
            let ok = response.body.get("ok");
            if response.status == 200 && ok == Some(&Value::Bool(true)) {
                return Ok(response.body);
            }
            let refused = ok == Some(&Value::Bool(false));
            let text = |k: &str| {
                refused
                    .then(|| response.body.get(k).and_then(Value::as_str))
                    .flatten()
            };
            return Err(Error::Refused {
                method: method.to_string(),
                error: text("error").unwrap_or("").to_string(),
                needed: text("needed").map(str::to_string),
                status: response.status,
                retry_after,
            });
        }
    }

    /// A file's bytes sent to the address Slack gave for it, which needs no
    /// token.
    pub async fn upload(&self, url: &str, bytes: Vec<u8>, source: &str) -> anyhow::Result<()> {
        let body = Body::File(bytes, FILE_TIMEOUT);
        let sent = net::post(url, &[], body, audit("HTTPS", source)).await;
        let status = sent
            .map_err(|e| anyhow::anyhow!("file upload: {e}"))?
            .status;
        if !(200..300).contains(&status) {
            bail!("file upload: HTTP {status}");
        }
        Ok(())
    }

    /// A file Slack keeps, fetched with the token.
    pub async fn download(&self, url: &str, source: &str) -> anyhow::Result<Vec<u8>> {
        let bearer = format!("Bearer {}", self.token);
        let headers = [("Authorization", bearer.as_str())];
        let got = net::get_file(url, &headers, FILE_TIMEOUT, audit("HTTPS", source)).await;
        let got = got.map_err(|e| anyhow::anyhow!("file download: {e}"))?;
        if !(200..300).contains(&got.status) {
            bail!("file download: HTTP {}", got.status);
        }
        Ok(got.bytes)
    }
}

fn audit<'a>(protocol: &'a str, source: &'a str) -> Audit<'a> {
    Audit {
        service: "Slack",
        protocol,
        source,
    }
}

/// A call's arguments as a form: each present one, an object or array as
/// JSON, a string as it is (`URLSearchParams`).
pub fn form_body(params: &Value) -> String {
    let Some(map) = params.as_object() else {
        return String::new();
    };
    let mut form = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in map.iter().filter(|(_, v)| !v.is_null()) {
        let text = match v {
            Value::String(s) => s.clone(),
            Value::Object(_) | Value::Array(_) => crate::util::json_compact(v),
            other => other.to_string(),
        };
        form.append_pair(k, &text);
    }
    form.finish()
}

/// The keychain service the Slack app's bot token is kept under.
pub const BOT_TOKEN_SERVICE: &str = "slack-relay-bot-token";

/// The file in your config directory naming the Slack app's owner,
/// `{ "owner": "U…" }`, outside any repository, since it names a person.
pub const OWNER_FILE: &str = "slack-relay.json";

/// A stored token, for this user's account, else stored for the service
/// alone. It asks the Keychain, a process, so never on the server's task.
pub fn token(service: &str) -> Option<String> {
    crate::platform::users_secret(service)
}

/// The bot's token: `SWITCHBOARD_SLACK_BOT_TOKEN`, else the stored secret,
/// as `day::slack_user` reads yours.
pub fn bot_token() -> Option<String> {
    std::env::var("SWITCHBOARD_SLACK_BOT_TOKEN")
        .ok()
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
        .or_else(|| token(BOT_TOKEN_SERVICE))
}

/// Whose Slack app this is: your Slack member ID, `slack-relay.json`'s
/// `owner`. The bot opens a DM with that member alone.
pub fn load_owner() -> Option<String> {
    owner_in(&crate::files::file(OWNER_FILE))
}

fn owner_in(file: &std::path::Path) -> Option<String> {
    static ID: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^[UW][A-Z0-9]+$").expect("a regex"));
    let config = crate::util::read_json(file)?;
    let owner = config.get("owner")?.as_str()?;
    ID.is_match(owner).then(|| owner.to_string())
}

/// The file in the state directory keeping the channel of the Slack app's
/// DM with its owner, `{ "dm": "D…" }`, as the last post found it.
pub const DM_FILE: &str = "slack-app.json";

/// The DM's channel kept in `state`, when a post has found it.
pub fn kept_dm(state: &std::path::Path) -> Option<String> {
    crate::util::read_json(state.join(DM_FILE))?
        .get("dm")?
        .as_str()
        .filter(|d| !d.is_empty())
        .map(str::to_string)
}

/// Why the bot may not make a call, or nothing: it reads a member
/// (`users.info`, `users.lookupByEmail`), opens its DM with `owner`
/// (`conversations.open`) and posts in that DM, `dm` (`chat.postMessage`),
/// and makes no other call.
pub fn refuse(
    method: &str,
    params: &Value,
    dm: Option<&str>,
    owner: Option<&str>,
) -> anyhow::Result<()> {
    let text = |k: &str| params.get(k).and_then(Value::as_str);
    match method {
        "users.info" | "users.lookupByEmail" => Ok(()),
        "conversations.open" if owner.is_some() && text("users") == owner => Ok(()),
        "conversations.open" => bail!("{method}: the Slack app only opens its DM with its owner"),
        "chat.postMessage" if dm.is_some() && text("channel") == dm => Ok(()),
        "chat.postMessage" => {
            let named = text("channel").unwrap_or("no channel");
            bail!("{method}: the Slack app only posts in its DM, not {named}")
        }
        _ => bail!("{method}: the Slack app doesn't make that call"),
    }
}

/// `text` posted as the bot at `base` (Slack's Web API, its `/` at the end)
/// in its DM with `owner`: the DM's channel and the message's ts. Each
/// call passes `refuse` first.
pub async fn post_to_owner(
    base: &str,
    bot_token: &str,
    owner: &str,
    text: &str,
    source: &str,
) -> anyhow::Result<(String, String)> {
    let client = Client {
        waits_out: 3,
        ..Client::new(base.to_string(), bot_token.to_string())
    };
    let open = serde_json::json!({ "users": owner });
    refuse("conversations.open", &open, None, Some(owner))?;
    let opened = client
        .call(Send::Form, "conversations.open", &open, source)
        .await?;
    let Some(dm) = opened.pointer("/channel/id").and_then(Value::as_str) else {
        bail!("conversations.open: no DM");
    };
    let post = serde_json::json!({ "channel": dm, "text": text });
    refuse("chat.postMessage", &post, Some(dm), Some(owner))?;
    let posted = client
        .call(Send::Form, "chat.postMessage", &post, source)
        .await?;
    let ts = posted.get("ts").and_then(Value::as_str).unwrap_or_default();
    Ok((dm.to_string(), ts.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_bot_reads_members_and_writes_only_to_its_owners_dm() {
        let (dm, owner) = (Some("D1"), Some("U1"));
        let ok = |m: &str, p: Value| refuse(m, &p, dm, owner).is_ok();
        assert!(ok("users.info", json!({ "user": "U9" })));
        assert!(ok("users.lookupByEmail", json!({ "email": "a@b.c" })));
        assert!(ok("conversations.open", json!({ "users": "U1" })));
        assert!(!ok("conversations.open", json!({ "users": "U2" })));
        assert!(!ok("conversations.open", json!({ "users": "U1,U2" })));
        assert!(ok(
            "chat.postMessage",
            json!({ "channel": "D1", "text": "x" })
        ));
        assert!(!ok(
            "chat.postMessage",
            json!({ "channel": "C2", "text": "x" })
        ));
        assert!(!ok("chat.update", json!({ "channel": "D1" })));
        assert!(!ok("conversations.history", json!({ "channel": "D1" })));
        let no_dm = refuse("chat.postMessage", &json!({ "channel": "D1" }), None, owner);
        assert!(no_dm.is_err());
    }

    #[test]
    fn the_owner_is_a_member_id_from_its_file() {
        let dir = std::env::temp_dir().join(format!("sb-slack-owner-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join(OWNER_FILE);
        assert_eq!(owner_in(&file), None);
        std::fs::write(&file, r#"{ "owner": "U0ABC" }"#).unwrap();
        assert_eq!(owner_in(&file).as_deref(), Some("U0ABC"));
        std::fs::write(&file, r#"{ "owner": "someone" }"#).unwrap();
        assert_eq!(owner_in(&file), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn arguments_go_form_encoded_with_objects_as_json() {
        let body = form_body(&json!({
            "channel": "D1",
            "text": "a b&c=é",
            "thread_ts": null,
            "unfurl_links": false,
            "blocks": [{ "type": "markdown" }],
        }));
        assert_eq!(
            body,
            "channel=D1&text=a+b%26c%3D%C3%A9&unfurl_links=false&blocks=%5B%7B%22type%22%3A%22markdown%22%7D%5D"
        );
    }
}

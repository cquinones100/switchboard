//! `switchboard slack-send`'s Slack side: where a message goes, from what
//! you named (a channel's name or ID, a person by handle, name or member
//! ID, or a Slack message's link), as the `Reply` that
//! `slack_reply::deliver` sends to, so a message Claude sends for you leaves
//! the one way the Slack view's reply box does: through your own token as
//! you, or as a draft through Claude's connector.
//!
//! An ID or a link needs nothing looked up. A name is looked up through
//! your own token (`conversations.list`, `users.list`), the connector
//! having no way the command can ask it; without one, the
//! `/switchboard:slack-send` skill finds the ID with the connector and
//! passes that. A person becomes your DM with them (`conversations.open`
//! through the token; without one, the member ID itself, which the
//! connector's draft takes for the DM).
//! New, with no tmux-version file behind it.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::{Value, json};

use super::slack::is_ts;
use super::slack_reply::Reply;
use super::slack_user::{Client, SETUP, api};

/// What the request audit counts its calls under.
const SOURCE: &str = "slack-send";
/// How many pages of a list are read before a name counts as not found.
const PAGES: usize = 20;

/// What `<where>` names, before anything is looked up.
#[derive(Clone, Debug, PartialEq)]
pub enum Named {
    /// A conversation's ID: a channel (`C…`, `G…`) or a DM (`D…`).
    Conversation(String),
    /// A member's ID (`U…`, `W…`), for your DM with them.
    Member(String),
    /// A message's link: its conversation and the thread it is in (the
    /// message's own when it starts none); a conversation's link names no
    /// thread. `site` is the workspace's address, for the sent message's
    /// link.
    Link {
        channel: String,
        thread: Option<String>,
        site: String,
    },
    /// A channel's name (`#general`, or `general`).
    Channel(String),
    /// A person's handle (`@ada`) or name.
    Person(String),
    /// A bare word: a channel's name, else a person's.
    Either(String),
}

/// Whether `where_` is a name, which only your token can look up; an ID or
/// a link is sent to as it is.
pub fn needs_lookup(where_: &str) -> bool {
    matches!(
        named(where_),
        Ok(Named::Channel(_) | Named::Person(_) | Named::Either(_))
    )
}

/// Whether `id` is a member's ID, which Slack takes for your DM with them.
pub fn is_member(id: &str) -> bool {
    is_id(id) && matches!(id.as_bytes()[0], b'U' | b'W')
}

/// Whether a draft to `where_` uses your token: to look a name up, or to
/// open your DM with a member; a conversation's ID or a link needs none.
pub fn draft_uses_token(where_: &str) -> bool {
    needs_lookup(where_) || matches!(named(where_), Ok(Named::Member(_)))
}

/// Whether `text` is shaped as a Slack ID.
fn is_id(text: &str) -> bool {
    text.len() >= 8 && super::slack::is_channel(text)
}

/// What `where_` names.
pub fn named(where_: &str) -> Result<Named, String> {
    static LINK: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
            r"^(https://[a-z0-9-]+\.(?:enterprise\.)?slack\.com)/archives/([A-Z0-9]+)(?:/p([0-9]{16}))?/?(?:\?(.*))?$",
        )
        .expect("a valid pattern")
    });
    let w = where_.trim();
    if w.is_empty() {
        return Err("Name where to send it: a channel, a person or a message's link.".into());
    }
    if w.starts_with("http") {
        let c = LINK
            .captures(w)
            .ok_or_else(|| format!("{w} isn't a Slack message's link."))?;
        let own = c
            .get(3)
            .map(|p| format!("{}.{}", &p.as_str()[..10], &p.as_str()[10..]));
        let given = c.get(4).and_then(|q| {
            q.as_str()
                .split('&')
                .find_map(|pair| pair.strip_prefix("thread_ts="))
                .filter(|t| is_ts(t))
                .map(str::to_string)
        });
        return Ok(Named::Link {
            channel: c[2].to_string(),
            thread: given.or(own),
            site: c[1].to_string(),
        });
    }
    if let Some(name) = w.strip_prefix('#') {
        return Ok(Named::Channel(name.to_string()));
    }
    if let Some(handle) = w.strip_prefix('@') {
        return Ok(Named::Person(handle.to_string()));
    }
    if is_id(w) {
        return Ok(match w.as_bytes()[0] {
            b'U' | b'W' => Named::Member(w.to_string()),
            _ => Named::Conversation(w.to_string()),
        });
    }
    Ok(Named::Either(w.to_string()))
}

/// Where a message goes, and the workspace's address when the link
/// named one.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub reply: Reply,
    pub site: Option<String>,
}

fn target(channel: String, thread: Option<String>, place: String, site: Option<String>) -> Target {
    let dm = channel.starts_with('D') || is_member(&channel);
    Target {
        reply: Reply {
            channel,
            thread,
            place,
            dm,
            starter: String::new(),
            author: String::new(),
            text: String::new(),
            replies: None,
            shown: None,
            link: None,
        },
        site,
    }
}

/// Where `where_` sends to, looked up through `client` (your own token)
/// where a name needs it.
pub async fn resolve(client: Option<&Client>, where_: &str) -> Result<Target, String> {
    let named = named(where_)?;
    let needs = |what: &str| {
        format!(
            "Can't look up {what} without your Slack sign-in ({SETUP}): name it by its ID or a message's link."
        )
    };
    let couldnt = |what: &str, why: &str| format!("Couldn't look up {what} in Slack: {why}.");
    match named {
        Named::Link {
            channel,
            thread,
            site,
        } => {
            let place = channel_place(client, &channel).await?;
            Ok(target(channel, thread, place, Some(site)))
        }
        Named::Conversation(channel) => {
            let place = channel_place(client, &channel).await?;
            Ok(target(channel, None, place, None))
        }
        // Your DM opened through the token; without one, or when it can't
        // open it, the member's ID itself, which Slack takes for your DM
        // with them, so a token that fails never stops the send.
        Named::Member(user) => match client {
            Some(c) => Ok(dm_or_member(c, &user).await),
            None => Ok(target(user.clone(), None, user, None)),
        },
        Named::Channel(name) => {
            let c = client.ok_or_else(|| needs(&format!("#{name}")))?;
            channel_named(c, &name)
                .await
                .map_err(|e| couldnt(&format!("#{name}"), &e))?
                .ok_or_else(|| format!("Slack has no channel named #{name} that you can see."))
        }
        Named::Person(name) => {
            let c = client.ok_or_else(|| needs(&format!("@{name}")))?;
            match person_named(c, &name)
                .await
                .map_err(|e| couldnt(&format!("@{name}"), &e))?
            {
                Some(user) => Ok(dm_or_member(c, &user).await),
                None => Err(format!("Slack has no one named @{name} that you can see.")),
            }
        }
        Named::Either(name) => {
            let c = client.ok_or_else(|| needs(&name))?;
            let found = channel_named(c, &name)
                .await
                .map_err(|e| couldnt(&name, &e))?;
            if let Some(found) = found {
                return Ok(found);
            }
            match person_named(c, &name)
                .await
                .map_err(|e| couldnt(&name, &e))?
            {
                Some(user) => Ok(dm_or_member(c, &user).await),
                None => Err(format!(
                    "Slack has no channel or person named {name} that you can see."
                )),
            }
        }
    }
}

/// A conversation as it is named to you: `#name` for a channel whose name
/// the token reads, else its ID, a token that fails never stopping the
/// send.
async fn channel_place(client: Option<&Client>, channel: &str) -> Result<String, String> {
    let Some(c) = client.filter(|_| !channel.starts_with('D')) else {
        return Ok(channel.to_string());
    };
    let Ok(name) = super::slack_api::conversation(c, channel, SOURCE).await else {
        return Ok(channel.to_string());
    };
    Ok(if name == channel || name.starts_with("mpdm-") {
        name
    } else {
        format!("#{name}")
    })
}

/// Your DM with `user`, or, when the token can't open it, the member's ID
/// itself, which Slack takes for that DM.
async fn dm_or_member(client: &Client, user: &str) -> Target {
    dm_with(client, user)
        .await
        .unwrap_or_else(|_| target(user.to_string(), None, user.to_string(), None))
}

/// Your DM with `user`, opened through the token, named by their name.
async fn dm_with(client: &Client, user: &str) -> Result<Target, String> {
    let said = api(
        client,
        false,
        "conversations.open",
        &json!({ "users": user }),
        SOURCE,
    )
    .await?;
    let channel = said
        .pointer("/channel/id")
        .and_then(Value::as_str)
        .filter(|c| is_id(c))
        .ok_or_else(|| format!("Slack opened no DM with {user}."))?
        .to_string();
    let name = super::slack_api::person(client, user, SOURCE)
        .await
        .map_or_else(|_| user.to_string(), |p| p.0);
    Ok(target(channel, None, name, None))
}

/// What `pick` takes in every page of a Slack list (`method`'s `key`), as
/// far as `PAGES`.
async fn find_in(
    client: &Client,
    method: &str,
    params: Value,
    key: &str,
    pick: impl Fn(&Value) -> bool,
) -> Result<Vec<Value>, String> {
    let mut found = Vec::new();
    let mut cursor = String::new();
    for _ in 0..PAGES {
        let mut p = params.clone();
        if !cursor.is_empty() {
            p["cursor"] = json!(cursor);
        }
        let said = api(client, true, method, &p, SOURCE).await?;
        let none = Vec::new();
        let items = said.get(key).and_then(Value::as_array).unwrap_or(&none);
        found.extend(items.iter().filter(|i| pick(i)).cloned());
        cursor = said
            .pointer("/response_metadata/next_cursor")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        if cursor.is_empty() {
            break;
        }
    }
    Ok(found)
}

/// The channel named `name` (`#` left off), among those you can see.
async fn channel_named(client: &Client, name: &str) -> Result<Option<Target>, String> {
    let name = name.trim_start_matches('#').to_lowercase();
    let found = find_in(
        client,
        "conversations.list",
        json!({ "types": "public_channel,private_channel", "exclude_archived": "true", "limit": "1000" }),
        "channels",
        |c| c.get("name").and_then(Value::as_str) == Some(name.as_str()),
    )
    .await?;
    Ok(found.into_iter().next().and_then(|c| {
        let id = c.get("id").and_then(Value::as_str).filter(|i| is_id(i))?;
        Some(target(id.to_string(), None, format!("#{name}"), None))
    }))
}

/// The member ID of the person whose handle, display name or full name is
/// `name`, case aside: a handle, which is one person's, before a name, and
/// a name two people share refused, naming their handles, rather than
/// sending to either.
async fn person_named(client: &Client, name: &str) -> Result<Option<String>, String> {
    let wanted = name.trim_start_matches('@').to_lowercase();
    let found = find_in(
        client,
        "users.list",
        json!({ "limit": "1000" }),
        "members",
        |u| {
            let is = |p: &str| {
                u.pointer(p)
                    .and_then(Value::as_str)
                    .is_some_and(|v| v.to_lowercase() == wanted)
            };
            u.get("deleted").and_then(Value::as_bool) != Some(true)
                && (is("/name") || is("/profile/display_name") || is("/real_name"))
        },
    )
    .await?;
    let text = |u: &Value, p: &str| {
        u.pointer(p)
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let chosen = match found
        .iter()
        .find(|u| text(u, "/name").to_lowercase() == wanted)
    {
        Some(u) => Some(u),
        None if found.len() > 1 => {
            let handles: Vec<String> = found
                .iter()
                .map(|u| format!("@{}", text(u, "/name")))
                .collect();
            return Err(format!(
                "More than one person is named {name} ({}): name them by their handle.",
                handles.join(", ")
            ));
        }
        None => found.first(),
    };
    Ok(chosen.and_then(|u| {
        u.get("id")
            .and_then(Value::as_str)
            .filter(|i| is_id(i))
            .map(str::to_string)
    }))
}

/// The sent message's link, in the workspace at `site`.
pub fn link_of(site: &str, reply: &Reply, ts: &str) -> Option<String> {
    let site = if site.ends_with('/') {
        site.to_string()
    } else {
        format!("{site}/")
    };
    super::slack_api::permalink(&site, &reply.channel, ts, reply.thread.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_where_names_is_read_from_its_shape() {
        assert_eq!(
            named(
                "https://acme.slack.com/archives/C0123ABCD/p1700000500000600?thread_ts=1700000000.000100&cid=C0123ABCD"
            ),
            Ok(Named::Link {
                channel: "C0123ABCD".into(),
                thread: Some("1700000000.000100".into()),
                site: "https://acme.slack.com".into(),
            })
        );
        assert_eq!(
            named("https://acme.slack.com/archives/C0123ABCD/p1700000500000600"),
            Ok(Named::Link {
                channel: "C0123ABCD".into(),
                thread: Some("1700000500.000600".into()),
                site: "https://acme.slack.com".into(),
            })
        );
        assert!(matches!(
            named("https://acme.slack.com/archives/D0123ABCD"),
            Ok(Named::Link { thread: None, .. })
        ));
        assert!(named("https://evil.example/archives/C0123ABCD/p1700000500000600").is_err());
        assert_eq!(named("#general"), Ok(Named::Channel("general".into())));
        assert_eq!(named("@ada"), Ok(Named::Person("ada".into())));
        assert_eq!(named("U0123ABCD"), Ok(Named::Member("U0123ABCD".into())));
        assert_eq!(
            named("C0123ABCD"),
            Ok(Named::Conversation("C0123ABCD".into()))
        );
        assert_eq!(
            named("Ada Lovelace"),
            Ok(Named::Either("Ada Lovelace".into()))
        );
        assert!(named(" ").is_err());
    }

    #[test]
    fn without_a_token_only_an_id_or_a_link_is_sent_to() {
        let r = |w: &str| crate::util::block_on(resolve(None, w));
        let to = r("https://acme.slack.com/archives/C0123ABCD/p1700000500000600").unwrap();
        assert_eq!(
            (to.reply.channel.as_str(), to.reply.thread.as_deref()),
            ("C0123ABCD", Some("1700000500.000600"))
        );
        assert_eq!(r("U0123ABCD").unwrap().reply.channel, "U0123ABCD");
        let why = r("#general").unwrap_err();
        assert!(why.contains("#general") && why.contains(SETUP), "{why}");
    }

    #[test]
    fn a_sent_messages_link_names_its_thread() {
        let to = target(
            "C1".into(),
            Some("1700000000.000100".into()),
            "#a".into(),
            None,
        );
        assert_eq!(
            link_of("https://acme.slack.com", &to.reply, "1700000500.000600").as_deref(),
            Some(
                "https://acme.slack.com/archives/C1/p1700000500000600?thread_ts=1700000000.000100&cid=C1"
            )
        );
    }

    #[cfg(feature = "net")]
    #[test]
    fn a_channel_a_person_and_a_link_resolve_through_the_token_and_an_unknown_name_fails() {
        use crate::fake_http::{Fake, Reply as Answer, Service};
        let mut fake = Fake::start(
            Service::Slack {
                token: "xoxp-test".into(),
            },
            |request| {
                let method = request.path().trim_start_matches("/api/");
                let body = match method {
                    "conversations.list" if !request.target.contains("cursor=") => json!({
                        "ok": true,
                        "channels": [{ "id": "C0000GEN1", "name": "general" }],
                        "response_metadata": { "next_cursor": "next" },
                    }),
                    "conversations.list" => json!({
                        "ok": true,
                        "channels": [{ "id": "C0000WEB1", "name": "web-app" }],
                    }),
                    "users.list" => json!({ "ok": true, "members": [
                        { "id": "U0000GONE", "name": "ada", "deleted": true },
                        { "id": "U00000ADA", "name": "ada", "real_name": "Ada Lovelace" },
                        { "id": "U00000AD2", "name": "ada2", "real_name": "Ada B" },
                        { "id": "U00000AD3", "name": "ada3", "real_name": "Ada B" },
                    ] }),
                    "conversations.open" => {
                        assert_eq!(request.json(), json!({ "users": "U00000ADA" }));
                        json!({ "ok": true, "channel": { "id": "D00000ADA" } })
                    }
                    "users.info" => json!({ "ok": true, "user": {
                        "name": "ada", "profile": { "display_name": "Ada" } } }),
                    "conversations.info" => {
                        json!({ "ok": true, "channel": { "name": "web-app" } })
                    }
                    _ => return None,
                };
                Some(Answer::json(200, body))
            },
        );
        let client = Client::new(format!("{}/api/", fake.url), "xoxp-test".into());
        let r = |w: &str| crate::util::block_on(resolve(Some(&client), w));

        let web = r("#web-app").unwrap().reply;
        assert_eq!(
            (web.channel.as_str(), web.place.as_str()),
            ("C0000WEB1", "#web-app")
        );
        assert_eq!(web.thread, None);

        for who in ["@ada", "Ada Lovelace"] {
            let dm = r(who).unwrap().reply;
            assert_eq!(
                (dm.channel.as_str(), dm.place.as_str(), dm.dm),
                ("D00000ADA", "Ada", true),
                "{who}"
            );
        }

        let thread = r("https://acme.slack.com/archives/C0000WEB1/p1700000500000600").unwrap();
        assert_eq!(thread.reply.place, "#web-app");
        assert_eq!(thread.reply.thread.as_deref(), Some("1700000500.000600"));

        // A token Slack refuses: an ID or a link is still sent to, named by
        // its ID; a name says why it couldn't be looked up.
        fake.expect_refusals();
        let refused = Client::new(format!("{}/api/", fake.url), "xoxp-revoked".into());
        let r2 = |w: &str| crate::util::block_on(resolve(Some(&refused), w));
        let link = r2("https://acme.slack.com/archives/C0000NEW1/p1700000500000600").unwrap();
        assert_eq!(link.reply.place, "C0000NEW1");
        let member = r2("U00000ADA").unwrap().reply;
        assert_eq!(
            (member.channel.as_str(), member.place.as_str()),
            ("U00000ADA", "U00000ADA")
        );
        let why = r2("#web-app").unwrap_err();
        assert!(
            why.starts_with("Couldn't look up #web-app in Slack: "),
            "{why}"
        );
        assert!(needs_lookup("#web-app") && !needs_lookup("U00000ADA"));
        assert!(draft_uses_token("U00000ADA") && !draft_uses_token("C0000WEB1"));

        let why = r("Ada B").unwrap_err();
        assert!(why.contains("@ada2") && why.contains("@ada3"), "{why}");

        let why = r("#nowhere").unwrap_err();
        assert!(why.contains("#nowhere"), "{why}");
        let why = r("nobody").unwrap_err();
        assert!(why.contains("nobody"), "{why}");
    }
}

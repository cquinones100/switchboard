//! `slack-send`: Send a Slack message as you, the way the Slack view's
//! reply box sends one, for the `/switchboard:slack-send` skill, which
//! drafts it and asks you first.
//!
//!   switchboard slack-send --to <where> --file <text file> [--draft]
//!
//! `<where>` is a channel (`#name` or its ID), a person (`@handle`, their
//! name or member ID, for your DM with them) or a Slack message's link (a
//! reply in its thread); `day::slack_send` resolves it. The text goes
//! through `slack_reply::deliver`: with your own Slack sign-in stored
//! (`switchboard setup slack-user`), posted as you through its token, with
//! no "Sent using Claude" line; with none, or with `--draft`, a draft in
//! that conversation through Claude's Slack connector, which you send
//! from Slack. A post whose outcome is unknown is never sent again another
//! way. It prints where it went and the message's link, or why it
//! failed.
//!
//! It refuses while Settings' `slack_send` is off, the default, since it
//! sends something of yours, and no skill or permission of Switchboard's
//! allows it, so Claude Code asks before each run.

use std::path::PathBuf;
use std::process::ExitCode;

use crate::day::slack_reply::{self, Delivered, Delivery, Way};
use crate::day::slack_send;
use crate::day::{Connector, Dirs};
use crate::settings::{self, Key};

const USAGE: &str = "usage: switchboard slack-send --to <channel, person or message link> --file <text file> [--draft]";

/// What it says while Settings' `slack_send` is off.
pub const OFF: &str = "Sending Slack messages for Claude is off: turn on Settings' \"Let Claude send Slack messages as you\" (switchboard setting slack_send on), then try again.";

#[derive(Debug, PartialEq)]
struct Args {
    to: String,
    file: PathBuf,
    draft: bool,
}

fn args_of(args: &[String]) -> Result<Args, String> {
    let (mut to, mut file, mut draft) = (None, None, false);
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--to" => to = it.next().cloned(),
            "--file" => file = it.next().map(PathBuf::from),
            "--draft" => draft = true,
            _ => return Err(USAGE.into()),
        }
    }
    match (to, file) {
        (Some(to), Some(file)) => Ok(Args { to, file, draft }),
        _ => Err(USAGE.into()),
    }
}

pub fn main(args: Vec<String>) -> ExitCode {
    let args = match args_of(&args) {
        Ok(a) => a,
        Err(e) => {
            eprintln!("{e}");
            return ExitCode::from(2);
        }
    };
    // On only when Settings says so: a schema without the key (an older
    // clone's) is off, never on.
    if settings::cached(Key::SLACK_SEND) != Some(serde_json::Value::Bool(true)) {
        eprintln!("{OFF}");
        return ExitCode::FAILURE;
    }
    let text = match std::fs::read_to_string(&args.file) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("Couldn't read {}: {e}", args.file.display());
            return ExitCode::FAILURE;
        }
    };
    let state = Dirs::here().state;
    let said = crate::util::block_on(async {
        // A draft to an ID or a link needs no token, so the Keychain isn't
        // asked for one.
        let token = if args.draft && !slack_send::draft_uses_token(&args.to) {
            None
        } else {
            slack_reply::token(&state).await
        };
        let site = slack_reply::sends_as_you(&state)
            .then(|| crate::day::slack_user::signed_in(&state))
            .flatten()
            .map(|s| s.url)
            .filter(|u| !u.is_empty());
        send(&crate::day::ClaudeNow, token, site, &args, &text).await
    });
    match said {
        Ok(lines) => {
            println!("{lines}");
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("{why}");
            ExitCode::FAILURE
        }
    }
}

/// Sends `text` where `args.to` names, through `token` unless `--draft`,
/// and says what happened, the link last; `site` is your workspace's
/// address, for the link of a message sent to anything but a link.
async fn send(
    connector: &impl Connector,
    token: Option<Result<crate::day::slack_user::Client, String>>,
    site: Option<String>,
    args: &Args,
    text: &str,
) -> Result<String, String> {
    if text.trim().is_empty() {
        return Err(format!("{} holds nothing to send.", args.file.display()));
    }
    // A draft to an ID or a link touches no token; a name needs it to be
    // looked up.
    let lookup = slack_send::needs_lookup(&args.to);
    if let (true, Some(Err(why))) = (lookup, &token) {
        return Err(format!(
            "Couldn't look up {} in Slack: {why}.",
            args.to.trim()
        ));
    }
    let client = token
        .as_ref()
        .and_then(|t| t.as_ref().ok())
        .filter(|_| !args.draft || slack_send::draft_uses_token(&args.to));
    let to = slack_send::resolve(client, &args.to).await?;
    let reply = to.reply;
    let token = if args.draft { None } else { token };
    // With no token, a draft: a message the connector sends carries a
    // "Sent using Claude" line.
    let Delivery {
        result,
        token_refused,
    } = slack_reply::deliver(connector, token, &reply, text, Way::Draft).await;
    let unused = token_refused.as_deref().map(slack_reply::token_unused);
    let place = describe(&reply);
    let mut lines = match result {
        Ok(Delivered::Sent(ts)) => {
            // A DM named by the member's ID has no conversation to link to.
            let link = ts
                .filter(|_| !slack_send::is_member(&reply.channel))
                .and_then(|ts| {
                    slack_send::link_of(to.site.as_deref().or(site.as_deref())?, &reply, &ts)
                });
            let mut out = vec![format!("Sent as you to {place}.")];
            out.extend(link);
            out
        }
        Ok(Delivered::Drafted(link)) => {
            let mut out = vec![format!(
                "Made a draft in {place}: send it from Slack (a draft, not sent)."
            )];
            out.extend(link);
            out
        }
        Err(none) => {
            let mut why = none.why;
            if let Some(u) = unused {
                why.push('\n');
                why.push_str(&u);
            }
            return Err(why);
        }
    };
    if let Some(u) = unused {
        lines.insert(1, u);
    }
    Ok(lines.join("\n"))
}

/// Where it went, in words.
fn describe(reply: &slack_reply::Reply) -> String {
    match (&reply.thread, reply.dm) {
        (_, true) => format!("your DM with {}", reply.place),
        (Some(ts), false) => format!("{}, in the thread at {ts}", reply.place),
        (None, false) => reply.place.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::connector::ConnectorError;
    use serde_json::{Value, json};
    use std::sync::Mutex;
    use std::time::Duration;

    /// A connector answering every call with `0`, keeping what it was asked.
    struct Answering(&'static str, Mutex<Vec<(String, Value)>>);

    impl Connector for Answering {
        fn call(
            &self,
            tool: &str,
            input: Value,
            _: Option<Duration>,
        ) -> impl Future<Output = Result<String, ConnectorError>> + Send {
            self.1.lock().unwrap().push((tool.to_string(), input));
            let answer = self.0.to_string();
            async move { Ok(answer) }
        }
    }

    fn args(to: &str, draft: bool) -> Args {
        Args {
            to: to.into(),
            file: "msg.txt".into(),
            draft,
        }
    }

    #[test]
    fn its_flags_are_read_and_anything_else_is_its_usage() {
        let a = |v: &[&str]| args_of(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(
            a(&["--to", "#general", "--file", "/tmp/m", "--draft"]),
            Ok(Args {
                to: "#general".into(),
                file: "/tmp/m".into(),
                draft: true
            })
        );
        assert_eq!(a(&["--to", "#general"]), Err(USAGE.into()));
        assert_eq!(a(&["--to", "x", "--file", "y", "--now"]), Err(USAGE.into()));
    }

    #[test]
    fn with_no_token_a_draft_is_made_in_that_conversation_and_said() {
        let slack = Answering(
            r#"{"channel_link":"https://acme.slack.com/archives/C0000WEB1","draft_id":"Dr1"}"#,
            Mutex::default(),
        );
        let link = "https://acme.slack.com/archives/C0000WEB1/p1700000000000100";
        let said =
            crate::util::block_on(send(&slack, None, None, &args(link, false), "On it")).unwrap();
        assert_eq!(
            said,
            "Made a draft in C0000WEB1, in the thread at 1700000000.000100: send it from Slack (a draft, not sent).\nhttps://acme.slack.com/archives/C0000WEB1/p1700000000000100?thread_ts=1700000000.000100&cid=C0000WEB1"
        );
        assert_eq!(
            slack.1.lock().unwrap().clone(),
            [(
                slack_reply::DRAFT_TOOL.to_string(),
                json!({ "channel_id": "C0000WEB1", "message": "On it", "thread_ts": "1700000000.000100" })
            )]
        );

        // Nothing to send, or nowhere it can find: nothing asked.
        let slack = Answering("", Mutex::default());
        assert!(
            crate::util::block_on(send(&slack, None, None, &args(link, false), "  \n")).is_err()
        );
        let why = crate::util::block_on(send(&slack, None, None, &args("#general", false), "hi"))
            .unwrap_err();
        assert!(why.contains("#general"), "{why}");
        // A sign-in that can't be read says why, rather than that there is
        // none.
        let gone = Some(Err("your Slack sign-in isn't stored any more".to_string()));
        let why = crate::util::block_on(send(&slack, gone, None, &args("#general", false), "hi"))
            .unwrap_err();
        assert!(why.contains("isn't stored any more"), "{why}");
        assert!(slack.1.lock().unwrap().is_empty());
    }

    #[cfg(feature = "net")]
    #[test]
    fn with_your_token_it_is_posted_as_you_to_a_channel_a_dm_and_a_thread() {
        use crate::day::slack_user::Client;
        use crate::fake_http::{Fake, Reply as Answer, Service};
        let posted = std::sync::Arc::new(Mutex::new(Vec::<Value>::new()));
        let fake = {
            let posted = posted.clone();
            Fake::start(
                Service::Slack {
                    token: "xoxp-test".into(),
                },
                move |request| {
                    let method = request.path().trim_start_matches("/api/");
                    let body = match method {
                        "chat.postMessage" => {
                            posted.lock().unwrap().push(request.json());
                            json!({ "ok": true, "channel": "C1", "ts": "1700000500.000600" })
                        }
                        "conversations.list" => json!({ "ok": true, "channels": [
                            { "id": "C0000GEN1", "name": "general" }] }),
                        "users.list" => json!({ "ok": true, "members": [
                            { "id": "U00000ADA", "name": "ada" }] }),
                        "conversations.open" => {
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
            )
        };
        let client = || {
            Some(Ok(Client::new(
                format!("{}/api/", fake.url),
                "xoxp-test".into(),
            )))
        };
        let site = || Some("https://acme.slack.com/".to_string());
        let slack = Answering("", Mutex::default());
        let go = |to: &str, draft: bool| {
            crate::util::block_on(send(&slack, client(), site(), &args(to, draft), "On it"))
        };

        assert_eq!(
            go("#general", false).unwrap(),
            "Sent as you to #general.\nhttps://acme.slack.com/archives/C0000GEN1/p1700000500000600"
        );
        assert_eq!(
            go("@ada", false).unwrap(),
            "Sent as you to your DM with Ada.\nhttps://acme.slack.com/archives/D00000ADA/p1700000500000600"
        );
        assert_eq!(
            go(
                "https://other.slack.com/archives/C0000WEB1/p1700000000000100",
                false
            )
            .unwrap(),
            "Sent as you to #web-app, in the thread at 1700000000.000100.\nhttps://other.slack.com/archives/C0000WEB1/p1700000500000600?thread_ts=1700000000.000100&cid=C0000WEB1"
        );
        assert_eq!(
            posted.lock().unwrap().clone(),
            [
                json!({ "channel": "C0000GEN1", "text": "On it" }),
                json!({ "channel": "D00000ADA", "text": "On it" }),
                json!({ "channel": "C0000WEB1", "text": "On it", "thread_ts": "1700000000.000100" }),
            ]
        );
        assert!(
            slack.1.lock().unwrap().is_empty(),
            "the connector isn't asked"
        );

        // --draft: a draft through the connector, the token only looking
        // the name up.
        let slack = Answering(
            r#"{"channel_link":"https://acme.slack.com/archives/C0000GEN1","draft_id":"Dr1"}"#,
            Mutex::default(),
        );
        let said = crate::util::block_on(send(
            &slack,
            client(),
            site(),
            &args("#general", true),
            "On it",
        ))
        .unwrap();
        assert!(said.starts_with("Made a draft in #general"), "{said}");
        assert_eq!(posted.lock().unwrap().len(), 3, "nothing more posted");
    }
}

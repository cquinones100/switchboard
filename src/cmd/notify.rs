//! `switchboard notify <text>`: text sent to you, the first way that
//! takes it: a DM from your Slack app's bot, when its token and its owner
//! are stored (`integrations::slack`); else a push to the phone app, when a
//! paired device has turned notifications on (`phone::push`); else a notification in Notifications, through the
//! server's `notice`. A way that fails passes it on to the next, saying why
//! on stderr. It prints which way it went, for the skill or person that ran
//! it (the `oncall` skill, `land-lock`'s landing notice).
//!
//! No setting: it runs only when a skill or the person runs it.

use std::process::ExitCode;

/// The ways, in the order tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Slack,
    Phone,
    Notifications,
}

impl Way {
    /// What `notify` prints once it went this way.
    pub fn words(self) -> &'static str {
        match self {
            Way::Slack => "Sent to your Slack app's DM.",
            Way::Phone => "Pushed to your phone.",
            Way::Notifications => "Added to Notifications.",
        }
    }
}

/// `text` sent the first way that takes it: the way, or why none did.
pub fn send(text: &str) -> Result<Way, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("nothing to send".into());
    }
    if let Some(way) = send_out(text) {
        return Ok(way);
    }
    match crate::mux::socket::ask(&["notice", text]) {
        Ok((0, _, _)) => Ok(Way::Notifications),
        Ok((_, _, err)) => Err(format!("Notifications: {}", err.trim())),
        Err(e) => Err(format!("Notifications: {e:#}")),
    }
}

/// `text` sent beyond the workspace, to Slack or the phone, as `send` tries
/// them: the way it went, or `None`, for a caller whose news Notifications
/// already has (`land-lock`'s landing notice).
pub fn send_out(text: &str) -> Option<Way> {
    // The owner first, a small file, so a computer with no Slack app asks
    // no Keychain.
    if let Some(owner) = crate::integrations::slack::load_owner()
        && let Some(token) = crate::integrations::slack::bot_token()
    {
        let base = crate::integrations::slack::api_base();
        let posted = crate::util::block_on(crate::integrations::slack::post_to_owner(
            &base, &token, &owner, text, "notify",
        ));
        match posted {
            Ok(_) => return Some(Way::Slack),
            Err(e) => eprintln!("switchboard notify: Slack: {e:#}"),
        }
    }
    match push(text) {
        Ok(true) => Some(Way::Phone),
        Ok(false) => None,
        Err(e) => {
            eprintln!("switchboard notify: the phone: {e}");
            None
        }
    }
}

/// `text` pushed to the phone: whether a push went out, `false` when no
/// paired device turned notifications on.
#[cfg(feature = "net")]
fn push(text: &str) -> Result<bool, String> {
    use crate::phone::{config, push};
    if push::listed_subscriptions().is_empty() {
        return Ok(false);
    }
    let key = push::key().map_err(|e| format!("no push key: {e:#}"))?;
    let name = config::read()
        .map(|c| c.name)
        .unwrap_or_else(|_| crate::platform::host_name());
    let sent = crate::util::block_on(push::send(&key, &name, text, ""));
    if sent
        .iter()
        .any(|(_, o)| matches!(o, push::Outcome::Sent(_)))
    {
        return Ok(true);
    }
    let words: Vec<String> = sent
        .iter()
        .map(|(device, outcome)| format!("{device}: {}", outcome.words()))
        .collect();
    Err(words.join("; "))
}

#[cfg(not(feature = "net"))]
fn push(_text: &str) -> Result<bool, String> {
    Ok(false)
}

const USAGE: &str = "usage: switchboard notify [--from <name>] [text...]: the text, or with none, stdin, sent to you; --from names who sent it, up to 40 letters, digits, spaces and . : _ -";

/// The text to send, with who sent it before it.
fn with_from(from: Option<&str>, text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("nothing to send".into());
    }
    let Some(from) = from else {
        return Ok(text.to_string());
    };
    let fits = !from.trim().is_empty()
        && from.chars().count() <= 40
        && from
            .chars()
            .all(|c| c.is_alphanumeric() || " .:_-".contains(c));
    if !fits {
        return Err("--from takes up to 40 letters, digits, spaces and . : _ -".into());
    }
    Ok(format!("*{from}*\n{text}"))
}

pub fn main(args: Vec<String>) -> ExitCode {
    let mut from = None;
    let mut rest = args.as_slice();
    match rest.first().map(String::as_str) {
        Some("-h" | "--help") => {
            println!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Some("--from") => match rest.get(1) {
            Some(name) => {
                from = Some(name.clone());
                rest = &rest[2..];
            }
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        },
        _ => {}
    }
    // The words from stdin when none are given, so a notice holding
    // another's text (an alert's) never passes through a shell's command.
    let text = if rest.is_empty() {
        let mut read = String::new();
        let _ = std::io::Read::read_to_string(&mut std::io::stdin(), &mut read);
        read
    } else {
        rest.join(" ")
    };
    let text = match with_from(from.as_deref(), &text) {
        Ok(text) => text,
        Err(why) => {
            eprintln!("switchboard notify: {why}\n{USAGE}");
            return ExitCode::from(2);
        }
    };
    match send(&text) {
        Ok(way) => {
            println!("{}", way.words());
            ExitCode::SUCCESS
        }
        Err(why) => {
            eprintln!("switchboard notify: {why}");
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_sent_it_goes_above_the_text_and_is_checked() {
        assert_eq!(with_from(None, "  hello \n").unwrap(), "hello");
        assert_eq!(with_from(Some("oncall"), "hi").unwrap(), "*oncall*\nhi");
        assert!(with_from(Some("on`call`"), "hi").is_err());
        assert!(with_from(Some(&"a".repeat(41)), "hi").is_err());
        assert!(with_from(None, "  ").is_err());
    }
}

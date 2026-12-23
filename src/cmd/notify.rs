//! `switchboard notify [--from <source>] [text]`: text sent to you, the
//! first way that takes it: a DM from your Slack app's bot, when its token
//! and its owner are stored (`integrations::slack`), the DM's channel kept
//! in the state directory (`slack::DM_FILE`) so the Slack view leaves its posts
//! out; else, while the macOS app is attached and you're at the computer, a
//! notification of the app's, through the server's `app-notice` command,
//! which follows Settings' `notifications`; else, while the phone's policy
//! pushes a notice (`remote::notify`, Settings' `phone`), a push to each
//! paired device that turned notifications on (`phone::push`), titled
//! `<computer> · <source>`; else a notification in Notifications, through
//! the server's `notice` command.
//! A way that fails passes it on to the next, saying why on stderr. It
//! prints which way it went, and exits 0 when Slack, the app or a push took
//! it and 1 when only Notifications did, for the skill that ran it
//! (`oncall`) to count as not reaching you. `land-lock`'s landing notice takes the Slack
//! step alone (`to_slack`), since Notifications has the landing already.
//!
//! No setting of its own: it runs only when a skill or the person runs it,
//! or when a repository's full tests fail (src/merge_queue/serve.rs), which
//! are watched only where repos.json names them.

use std::process::ExitCode;

use crate::integrations::slack;

/// The ways, in the order tried.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Slack,
    App,
    Phone,
    Notifications,
}

impl Way {
    /// What `notify` prints once it went this way.
    pub fn words(self) -> &'static str {
        match self {
            Way::Slack => "Sent to your Slack app's DM.",
            Way::App => "Shown by the macOS app.",
            Way::Phone => "Pushed to your phone.",
            Way::Notifications => "Added to Notifications.",
        }
    }
}

/// `text` from `source` sent the first way that takes it: the way, or why
/// none did.
pub fn send(text: &str, source: Option<&str>) -> Result<Way, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("nothing to send".into());
    }
    let slack_text = match source {
        Some(source) => format!("*{source}*\n{text}"),
        None => text.to_string(),
    };
    if to_slack(&slack_text) {
        return Ok(Way::Slack);
    }
    if in_app(text, source.unwrap_or("Switchboard")) {
        return Ok(Way::App);
    }
    match push(text, source.unwrap_or("Switchboard")) {
        Ok(true) => return Ok(Way::Phone),
        Ok(false) => {}
        Err(e) => eprintln!("switchboard notify: the phone: {e}"),
    }
    let noticed = match source {
        Some(source) => format!("{source}: {text}"),
        None => text.to_string(),
    };
    match crate::mux::socket::ask(&["notice", &noticed]) {
        Ok((0, _, _)) => Ok(Way::Notifications),
        Ok((_, _, err)) => Err(format!("Notifications: {}", err.trim())),
        Err(e) => Err(format!("Notifications: {e:#}")),
    }
}

/// `text` shown by the attached macOS app: whether it was. An app not
/// attached is no failure, so nothing is said of it.
fn in_app(text: &str, source: &str) -> bool {
    let asked = crate::mux::socket::ask(&["app-notice", "-s", source, "--", text]);
    matches!(asked, Ok((0, _, _)))
}

/// `text` posted in the Slack app's DM: whether it was. The DM's channel
/// is kept for the Slack view. The owner is read first, a small file, so a
/// computer with no Slack app asks no Keychain.
pub fn to_slack(text: &str) -> bool {
    let Some(owner) = crate::integrations::slack::load_owner() else {
        return false;
    };
    let Some(token) = crate::integrations::slack::bot_token() else {
        return false;
    };
    let base = crate::integrations::slack::api_base();
    let posted = crate::util::block_on(crate::integrations::slack::post_to_owner(
        &base, &token, &owner, text, "notify",
    ));
    match posted {
        Ok((dm, _)) => {
            let state = crate::paths::state_dir();
            if slack::kept_dm(&state).as_deref() != Some(dm.as_str()) {
                let _ = crate::util::make_dirs(&state);
                let _ = crate::util::write_atomic(
                    state.join(slack::DM_FILE),
                    serde_json::json!({ "dm": dm }).to_string(),
                );
            }
            true
        }
        Err(e) => {
            eprintln!("switchboard notify: Slack: {e:#}");
            false
        }
    }
}

/// `text` pushed to the phone, titled `<computer> · <source>`: whether a
/// push went out, `false` while the phone's policy pushes no notice or no
/// paired device turned notifications on.
#[cfg(all(feature = "net", feature = "phone"))]
fn push(text: &str, source: &str) -> Result<bool, String> {
    use crate::phone::{config, push};
    use crate::remote::notify::{Kind, pushes};
    if !pushes(&crate::settings::setting, Kind::Notices) || push::listed_subscriptions().is_empty()
    {
        return Ok(false);
    }
    let key = push::key().map_err(|e| format!("no push key: {e:#}"))?;
    let name = config::read()
        .map(|c| c.name)
        .unwrap_or_else(|_| crate::platform::host_name());
    let title = format!("{name} · {source}");
    let body = push_body(text);
    let sent = crate::util::block_on(push::send(&key, &title, &body, ""));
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

/// A push is one record of 4 KB, which the push services cap too, so its
/// body is the text's first `PUSH_BYTES` bytes, at a character's edge and
/// ended with `…` when cut; the Slack post and the notice keep it whole.
#[cfg(all(feature = "net", feature = "phone"))]
const PUSH_BYTES: usize = 1_000;

#[cfg(all(feature = "net", feature = "phone"))]
fn push_body(text: &str) -> String {
    if text.len() <= PUSH_BYTES {
        return text.to_string();
    }
    let at = (0..=PUSH_BYTES)
        .rev()
        .find(|i| text.is_char_boundary(*i))
        .unwrap_or(0);
    format!("{}…", &text[..at])
}

#[cfg(not(all(feature = "net", feature = "phone")))]
fn push(_text: &str, _source: &str) -> Result<bool, String> {
    Ok(false)
}

const USAGE: &str = "usage: switchboard notify [--from <source>] [text...]: the text, or with none, stdin, sent to you; --from names who sent it, up to 40 letters, digits, spaces and . : _ -";

/// Whether `source` may name who sent a notice.
fn source_fits(source: &str) -> bool {
    !source.trim().is_empty()
        && source.chars().count() <= 40
        && source
            .chars()
            .all(|c| c.is_alphanumeric() || " .:_-".contains(c))
}

pub fn main(args: Vec<String>) -> ExitCode {
    if matches!(args.first().map(String::as_str), Some("-h" | "--help")) {
        println!("{USAGE}");
        return ExitCode::SUCCESS;
    }
    // `--from <source>` wherever it is, as the relay's notify took it.
    let mut rest = args.clone();
    let mut from = None;
    if let Some(at) = rest.iter().position(|a| a == "--from") {
        match rest.get(at + 1).filter(|s| source_fits(s)) {
            Some(name) => from = Some(name.clone()),
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        }
        rest.drain(at..at + 2);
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
    if text.trim().is_empty() {
        eprintln!("switchboard notify: nothing to send\n{USAGE}");
        return ExitCode::from(2);
    }
    match send(&text, from.as_deref()) {
        Ok(way) => {
            println!("{}", way.words());
            match way {
                Way::Notifications => ExitCode::from(1),
                _ => ExitCode::SUCCESS,
            }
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
    fn a_source_is_a_short_plain_name() {
        assert!(source_fits("oncall"));
        assert!(source_fits("deploy: web-1"));
        assert!(!source_fits("on`call`"));
        assert!(!source_fits(&"a".repeat(41)));
        assert!(!source_fits("  "));
    }

    #[cfg(all(feature = "net", feature = "phone"))]
    #[test]
    fn a_long_notice_is_cut_for_a_push() {
        assert_eq!(push_body("short"), "short");
        let long = "é".repeat(PUSH_BYTES);
        let body = push_body(&long);
        assert!(body.len() <= PUSH_BYTES + '…'.len_utf8(), "{}", body.len());
        assert!(body.ends_with('…') && body.starts_with('é'));
    }

    #[test]
    fn the_dm_kept_is_read_back() {
        let dir = std::env::temp_dir().join(format!("sb-notify-dm-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(slack::kept_dm(&dir), None);
        std::fs::write(dir.join(slack::DM_FILE), r#"{"dm":"D1"}"#).unwrap();
        assert_eq!(slack::kept_dm(&dir).as_deref(), Some("D1"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

//! Opening a link in the browser, as tmux/open-url.sh did for every link
//! Switchboard opened (mission control's menus, the link view, M-r, M-l, the
//! ticket and merge queue commands): in the Chrome profile
//! `~/.config/switchboard/browser.json` gives the link's site, else in its
//! default profile, else with whatever the desktop opens links with
//! (`platform::open`). The file is yours, never in a repository:
//!
//! ```json
//! { "hosts": { "linear.app": "Profile 2", "slack.com": "Profile 2" }, "default": "Profile 1",
//!   "calendar": "Profile 3" }
//! ```
//!
//! `calendar` is the profile signed in to your calendar's Google account:
//! the Calendar view's joins and "Open in Google Calendar", and a meeting's
//! notification's, open there whatever the link's host (a call is on Meet,
//! Zoom or a company's own domain), and by their site while it is unset.
//!
//! A site matches itself and its subdomains, the longest match winning, and
//! a host ends at a `/`, `:`, `?` or `#`, so a link's fragment can't pick
//! another site's profile. A profile is the folder Chrome keeps it in, as
//! chrome://version names it ("Profile 2"); one written as the name Chrome
//! shows ("Work") is found by that name in Chrome's Local State, which the
//! Settings view's Default Chrome profile row lists too. With the
//! chrome_profiles setting off, every link opens in the default browser.
//!
//! On macOS Chrome opens with `open -na "Google Chrome" --args
//! --profile-directory=…`, as chrome-profile.sh ran it; on Linux the first
//! of google-chrome and Chromium installed is run with the same flag. Where
//! neither is, the link opens in the default browser, its profile unchosen.
//! Opening a link reaches no service itself, so nothing is counted in the
//! request audit, as open-url.sh counted nothing.
//!
//! A profile's link starts a new Chrome process, which hands the link to the
//! running Chrome and exits, and macOS assesses that process (Gatekeeper, and
//! any security agent) before it runs, which can take seconds; a link with
//! no profile chosen goes to the running browser at once. So whatever opens
//! a link says where it is going (`opening_words`) until the browser comes to
//! the front (`open_url_watched`): the server through `Views::open_link`,
//! mission control under its busy box, the notes app and the pager on their
//! message lines. Nothing else calls `open_url` or `open_in_background`
//! (tests/it/links.rs checks).

use crate::settings::Key;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Result, bail};
use serde_json::Value;

use crate::usage::own::{Profile, profiles_in};
use crate::{paths, platform, settings, util};

/// Where a link opens.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Browser {
    /// Chrome, in the profile kept in this folder.
    Chrome(String),
    /// Whatever the desktop opens links with.
    Default,
}

/// Whose profile a link opens in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Via {
    /// The one browser.json gives its own site.
    Link,
    /// The one it gives this site (`awsapps.com` for the AWS login, whose
    /// pages are on AWS's sign-in hosts), else the one Chrome picks.
    Site(String),
    /// The calendar's (`calendar`), else its own site's.
    Calendar,
}

/// `~/.config/switchboard/browser.json`.
pub fn browser_file() -> PathBuf {
    paths::config_dir().join("browser.json")
}

/// A link's host, in lower case: what follows `scheme://` up to the first
/// `/`, `?` or `#`, without a user before an `@` or a port after a `:`.
/// `None` for anything but an http or https link.
pub fn host_of(url: &str) -> Option<String> {
    let scheme = url.get(..8).unwrap_or(url).to_ascii_lowercase();
    let rest = if scheme.starts_with("https://") {
        &url[8..]
    } else if scheme.starts_with("http://") {
        &url[7..]
    } else {
        return None;
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or(rest);
    let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = if let Some(bracketed) = host.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or(bracketed)
    } else {
        host.split(':').next().unwrap_or(host)
    };
    (!host.is_empty()).then(|| host.to_ascii_lowercase())
}

/// The profile browser.json gives a host: the longest of its `hosts` the
/// host is, or is a subdomain of, else its `default`.
pub fn profile_for(host: &str, config: &Value) -> Option<String> {
    let named = config
        .get("hosts")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(site, profile)| {
            let site = site.trim().to_ascii_lowercase();
            let profile = profile.as_str()?.trim();
            let matches = !site.is_empty() && (host == site || host.ends_with(&format!(".{site}")));
            (matches && !profile.is_empty()).then(|| (site.len(), profile.to_string()))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, profile)| profile);
    named.or_else(|| {
        config
            .get("default")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_string)
    })
}

/// The profile browser.json gives calendar links, when it names one.
pub fn calendar_profile(config: &Value) -> Option<String> {
    config
        .get("calendar")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|p| !p.is_empty())
        .map(str::to_string)
}

/// A profile as Chrome keeps it: a folder Local State lists, as given; a
/// name Chrome shows for one, as that one's folder; anything else as given,
/// since Chrome makes a profile it doesn't know yet.
pub fn profile_dir(profile: &str, profiles: Option<&[Profile]>) -> String {
    let Some(profiles) = profiles else {
        return profile.to_string();
    };
    if profiles.iter().any(|p| p.dir == profile) {
        return profile.to_string();
    }
    profiles
        .iter()
        .find(|p| p.name.eq_ignore_ascii_case(profile))
        .map_or_else(|| profile.to_string(), |p| p.dir.clone())
}

/// Where a link opens: the profile `config` (browser.json) gives it `via`,
/// found among Chrome's `profiles`, while `profiles_on` (the chrome_profiles
/// setting); else the default browser.
pub fn choose(
    url: &str,
    via: &Via,
    config: &Value,
    profiles: Option<&[Profile]>,
    profiles_on: bool,
) -> Browser {
    if !profiles_on {
        return Browser::Default;
    }
    let by_site = || host_of(url).and_then(|host| profile_for(&host, config));
    let profile = match via {
        Via::Link => by_site(),
        Via::Site(site) => profile_for(&site.trim().to_ascii_lowercase(), config),
        Via::Calendar => calendar_profile(config).or_else(by_site),
    };
    match profile {
        Some(profile) => Browser::Chrome(profile_dir(&profile, profiles)),
        // The AWS login with no profile named for it still opens in Chrome,
        // in the profile Chrome picks, as aws-login.sh's BROWSER did.
        None if matches!(via, Via::Site(_)) => Browser::Chrome(String::new()),
        None => Browser::Default,
    }
}

/// Where a link opens, as said while it does: the browser `choose` picks,
/// and the name Chrome shows for the profile, when Local State has one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Destination {
    pub browser: Browser,
    pub profile_name: Option<String>,
}

/// `choose`, with the profile's name from Chrome's `profiles`.
pub fn destination_in(
    url: &str,
    via: &Via,
    config: &Value,
    profiles: Option<&[Profile]>,
    profiles_on: bool,
) -> Destination {
    let browser = choose(url, via, config, profiles, profiles_on);
    let profile_name = match &browser {
        Browser::Chrome(dir) => profiles
            .into_iter()
            .flatten()
            .find(|p| &p.dir == dir)
            .map(|p| p.name.clone()),
        Browser::Default => None,
    };
    Destination {
        browser,
        profile_name,
    }
}

/// Where a link opens, from browser.json, Chrome's Local State and the
/// chrome_profiles setting. Reads files, so off the server's task.
pub fn destination(url: &str, via: &Via) -> Destination {
    let config = util::read_json(browser_file()).unwrap_or(Value::Null);
    let profiles = platform::chrome_local_state().and_then(|f| profiles_in(&f));
    destination_in(
        url.trim(),
        via,
        &config,
        profiles.as_deref(),
        settings::is_on(Key::CHROME_PROFILES),
    )
}

/// What shows while a link opens: "Opening github.com in Chrome · Work…",
/// or "Opening github.com in your browser…".
pub fn words_for(url: &str, to: &Destination) -> String {
    let host = host_of(url.trim()).unwrap_or_else(|| "the link".into());
    let words = match &to.browser {
        // No profile: the one Chrome picks itself (the AWS login's).
        Browser::Chrome(dir) if dir.is_empty() => format!("Opening {host} in Chrome…"),
        Browser::Chrome(dir) => {
            let profile = to.profile_name.as_deref().unwrap_or(dir);
            format!("Opening {host} in Chrome · {profile}…")
        }
        Browser::Default => format!("Opening {host} in your browser…"),
    };
    // Without control characters, which a crafted link or a profile's name
    // could carry to a terminal the words are printed on, or into a
    // message's rows.
    words.chars().filter(|c| !c.is_control()).collect()
}

/// `words_for` the link's destination `via`. Reads files.
pub fn opening_words(url: &str, via: &Via) -> String {
    words_for(url, &destination(url, via))
}

/// How long opening a link waits for the browser to come to the front, and,
/// where the app in front can't be told (Linux), how long it holds anyway.
pub const OPEN_WAIT: Duration = Duration::from_secs(8);
const OPEN_HOLD: Duration = Duration::from_secs(1);

/// Opens a link, then waits until another app comes to the front (the
/// browser, or any you go to meanwhile), at most `OPEN_WAIT`, as daemon.js's
/// `openUrl` waited on `frontApp`. Gives whether one did; where the app in
/// front can't be told, true after a moment. Blocking.
pub(crate) fn open_url_watched(url: &str, via: &Via) -> Result<bool> {
    let before = platform::front_app();
    open_url_as(url, via)?;
    Ok(front_changed(before))
}

/// After a link was handed over with `before` the app in front: whether
/// another came to the front within `OPEN_WAIT`; true after a moment where
/// it can't be told. Blocking.
pub(crate) fn front_changed(before: Option<String>) -> bool {
    let Some(before) = before else {
        std::thread::sleep(OPEN_HOLD);
        return true;
    };
    let until = Instant::now() + OPEN_WAIT;
    while Instant::now() < until {
        if platform::front_app().as_deref() != Some(&*before) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
    false
}

/// Opens an http or https link as the module's comment says. Blocking for
/// as long as it takes to hand the link over (a moment): the server calls
/// it on a blocking thread (`open_in_background`).
pub(crate) fn open_url(url: &str) -> Result<()> {
    open_url_as(url, &Via::Link)
}

/// `open_url`, the profile chosen `via` rather than by the link's own
/// site: the AWS login's, whose profile is the one browser.json gives its
/// access portal, `awsapps.com`, as aws-login.sh chose it, or the calendar's.
pub fn open_url_as(url: &str, via: &Via) -> Result<()> {
    let url = url.trim();
    if host_of(url).is_none() {
        bail!("{url} isn't a web link");
    }
    let config = util::read_json(browser_file()).unwrap_or(Value::Null);
    let profiles = platform::chrome_local_state().and_then(|f| profiles_in(&f));
    let profiles_on = settings::is_on(Key::CHROME_PROFILES);
    match choose(url, via, &config, profiles.as_deref(), profiles_on) {
        // No Chrome to run: the link still opens, in the default browser.
        Browser::Chrome(profile) => open_in_chrome(url, &profile).or_else(|_| platform::open(url)),
        Browser::Default => platform::open(url),
    }
}

#[cfg(target_os = "macos")]
fn open_in_chrome(url: &str, profile: &str) -> Result<()> {
    // No profile: the one Chrome picks itself.
    let chosen = format!("--profile-directory={profile}");
    let mut args = vec!["-na", "Google Chrome", "--args"];
    if !profile.is_empty() {
        args.push(&chosen);
    }
    args.push(url);
    util::run("open", args).map(|_| ())
}

#[cfg(not(target_os = "macos"))]
fn open_in_chrome(url: &str, profile: &str) -> Result<()> {
    use std::process::{Command, Stdio};
    // Chromium first when its folder is where the profiles were read from.
    let chromium_first =
        platform::chrome_local_state().is_some_and(|f| f.to_string_lossy().contains("/chromium/"));
    let mut names = vec!["google-chrome", "google-chrome-stable"];
    let chromium = ["chromium", "chromium-browser"];
    if chromium_first {
        names.splice(0..0, chromium);
    } else {
        names.extend(chromium);
    }
    let Some(chrome) = names.iter().find_map(|n| util::which(n)) else {
        bail!("Chrome isn't installed");
    };
    let mut command = Command::new(chrome);
    // No profile: the one Chrome picks itself.
    if !profile.is_empty() {
        command.arg(format!("--profile-directory={profile}"));
    }
    let mut child = command
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // A Chrome already running takes the link and this one ends at once; a
    // Chrome started here runs on. Either way it is waited for elsewhere, so
    // it never lingers as a zombie of the server's.
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

/// `switchboard open-url <url>`: what open-url.sh was, for scripts, skills
/// and gh's `--web` (as its `GH_BROWSER`, which every pane's environment
/// sets). `--as <site>` chooses the profile as for a link on that site.
pub fn main(args: Vec<String>) -> std::process::ExitCode {
    let (via, url) = match args.as_slice() {
        [url] => (Via::Link, url),
        [flag, site, url] if flag == "--as" => (Via::Site(site.clone()), url),
        _ => {
            eprintln!("Usage: switchboard open-url [--as <site>] <url>");
            return std::process::ExitCode::from(2);
        }
    };
    // In a pane of the workspace, the server says where it is going (gh's
    // --web, the AWS login's page), as every link Switchboard opens does.
    if crate::mux::socket::in_pane() {
        let words = opening_words(url, &via);
        let _ = crate::mux::socket::ask(&["say", "--", &words]);
    }
    match open_url_as(url, &via) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("open-url: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn profiles() -> Vec<Profile> {
        vec![
            Profile {
                dir: "Default".into(),
                name: "Person 1".into(),
            },
            Profile {
                dir: "Profile 2".into(),
                name: "Work".into(),
            },
        ]
    }

    #[test]
    fn a_host_ends_where_a_link_says_it_does() {
        assert_eq!(
            host_of("https://Linear.app/x/issue/A-1"),
            Some("linear.app".into())
        );
        assert_eq!(host_of("http://localhost:3000/a"), Some("localhost".into()));
        assert_eq!(
            host_of("https://github.com#linear.app"),
            Some("github.com".into())
        );
        assert_eq!(
            host_of("https://github.com?x=linear.app"),
            Some("github.com".into())
        );
        assert_eq!(host_of("https://me@linear.app/"), Some("linear.app".into()));
        assert_eq!(host_of("HTTPS://GitHub.com"), Some("github.com".into()));
        assert_eq!(host_of("file:///tmp/x"), None);
        assert_eq!(host_of("https://"), None);
    }

    #[test]
    fn a_link_opens_in_its_sites_profile_else_the_default_else_the_browser() {
        let config = json!({ "hosts": { "linear.app": "Profile 2", "app.linear.app": "Work" }, "default": "Profile 1" });
        let local = profiles();
        let at = |url: &str| choose(url, &Via::Link, &config, Some(&local), true);
        assert_eq!(
            at("https://linear.app/x/issue/ABC-1"),
            Browser::Chrome("Profile 2".into())
        );
        assert_eq!(
            at("https://team.linear.app/"),
            Browser::Chrome("Profile 2".into()),
            "a subdomain of a site named"
        );
        assert_eq!(
            at("https://app.linear.app/"),
            Browser::Chrome("Profile 2".into()),
            "the longest site wins, and a name Chrome shows is its folder"
        );
        assert_eq!(
            at("https://github.com/o/r/pull/12345"),
            Browser::Chrome("Profile 1".into())
        );
        assert_eq!(
            at("https://notlinear.app/"),
            Browser::Chrome("Profile 1".into()),
            "only the site and its subdomains"
        );
        assert_eq!(
            at("https://github.com/#linear.app"),
            Browser::Chrome("Profile 1".into()),
            "a fragment can't pick another site's profile"
        );

        let no_default = json!({ "hosts": { "linear.app": "Profile 2" } });
        assert_eq!(
            choose(
                "https://github.com/o/r",
                &Via::Link,
                &no_default,
                None,
                true
            ),
            Browser::Default
        );
        assert_eq!(
            choose(
                "https://linear.app/x",
                &Via::Link,
                &config,
                Some(&local),
                false
            ),
            Browser::Default,
            "chrome_profiles off"
        );
        assert_eq!(
            choose("https://linear.app/x", &Via::Link, &Value::Null, None, true),
            Browser::Default,
            "no browser.json"
        );
    }

    #[test]
    fn opening_a_link_says_the_site_and_the_profile_chrome_shows() {
        let config = json!({ "hosts": { "github.com": "Profile 2", "linear.app": "Profile 9" }, "default": "Default" });
        let local = profiles();
        let words = |url: &str| {
            words_for(
                url,
                &destination_in(url, &Via::Link, &config, Some(&local), true),
            )
        };
        assert_eq!(
            destination_in(
                "https://github.com/o/r",
                &Via::Link,
                &config,
                Some(&local),
                true
            ),
            Destination {
                browser: Browser::Chrome("Profile 2".into()),
                profile_name: Some("Work".into()),
            }
        );
        assert_eq!(
            words("https://github.com/o/r"),
            "Opening github.com in Chrome · Work…"
        );
        assert_eq!(
            words("https://example.com/"),
            "Opening example.com in Chrome · Person 1…",
            "the default profile"
        );
        assert_eq!(
            words("https://linear.app/x"),
            "Opening linear.app in Chrome · Profile 9…",
            "a profile Local State doesn't list, by its folder"
        );
        let none = destination_in(
            "https://github.com/o/r",
            &Via::Link,
            &Value::Null,
            Some(&local),
            true,
        );
        assert_eq!(none.profile_name, None);
        assert_eq!(
            words_for("https://git\u{1b}]52;c;eA==\u{7}hub.com/", &none),
            "Opening git]52;c;ea==hub.com in your browser…",
            "no control characters"
        );
        assert_eq!(
            words_for("https://github.com/o/r", &none),
            "Opening github.com in your browser…"
        );
    }

    #[test]
    fn a_profile_is_found_by_its_folder_or_its_name() {
        let local = profiles();
        assert_eq!(profile_dir("Profile 2", Some(&local)), "Profile 2");
        assert_eq!(profile_dir("work", Some(&local)), "Profile 2");
        assert_eq!(profile_dir("Profile 9", Some(&local)), "Profile 9");
        assert_eq!(profile_dir("Work", None), "Work");
    }
    #[test]
    fn a_calendar_link_opens_in_the_calendars_profile_while_it_is_set() {
        let config = json!({ "hosts": { "zoom.us": "Profile 2" }, "default": "Default", "calendar": "Profile 3" });
        let join = "https://acme.zoom.us/j/1";
        assert_eq!(
            choose(join, &Via::Calendar, &config, None, true),
            Browser::Chrome("Profile 3".into()),
            "the calendar's profile wins over its host's"
        );
        assert_eq!(
            choose(join, &Via::Link, &config, None, true),
            Browser::Chrome("Profile 2".into()),
            "any other link by its site"
        );
        let unset = json!({ "hosts": { "zoom.us": "Profile 2" }, "calendar": " " });
        assert_eq!(
            choose(join, &Via::Calendar, &unset, None, true),
            Browser::Chrome("Profile 2".into()),
            "unset, by its site"
        );
        assert_eq!(
            choose(join, &Via::Calendar, &config, None, false),
            Browser::Default,
            "chrome_profiles off"
        );
    }

    #[test]
    fn the_aws_login_opens_in_its_portals_profile_else_in_chrome() {
        let config = json!({ "hosts": { "awsapps.com": "Profile 2" }, "default": "Default" });
        let page = "https://signin.aws.amazon.com/x";
        let aws = Via::Site("awsapps.com".into());
        assert_eq!(
            choose(page, &aws, &config, None, true),
            Browser::Chrome("Profile 2".into())
        );
        assert_eq!(
            choose(page, &aws, &Value::Null, None, true),
            Browser::Chrome(String::new())
        );
        assert_eq!(choose(page, &aws, &config, None, false), Browser::Default);
    }
}

//! What a tapped push led to on the phone, for phone.log. Tapping a tab's
//! push with the app in the background once showed the drawer rather than
//! the tab, and nothing recorded what a tap did, so which step lost it
//! couldn't be told. So the page (`assets/phone/app.js`'s `reportTap`)
//! says, once a tap, what it did with it, in a header on the request it
//! already makes to `/api/me` (`X-Switchboard-Tap: tab=<n>&kept=<yes|no>&
//! worker=<build>&did=<opened|drawer|old|nothing>`), and the server writes
//! the line this module makes of it.

use std::path::Path;

/// The request header a tapped push's outcome comes in.
pub const HEADER: &str = "x-switchboard-tap";

/// The phone.log line for `device`'s tap that `header` describes, or None
/// when it names no outcome this knows.
pub fn line(device: &str, header: &str) -> Option<String> {
    let mut tab = String::new();
    let mut kept = false;
    let mut worker = String::from("unknown");
    let mut did = String::new();
    for (key, value) in url::form_urlencoded::parse(header.as_bytes()) {
        // Only what a tab's number or a build holds, so a line can't be
        // made to say something else.
        let value: String = value
            .chars()
            .filter(|c| c.is_ascii_alphanumeric() || *c == '+')
            .take(40)
            .collect();
        match &*key {
            "tab" => tab = value,
            "kept" => kept = value == "yes",
            "worker" if !value.is_empty() => worker = value,
            "did" => did = value,
            _ => {}
        }
    }
    let outcome = match did.as_str() {
        "opened" => "opened the tab",
        "drawer" => "showed the drawer, since the tab isn't open any more",
        "old" => "left it, since it was tapped over a minute before",
        "nothing" => "found no tab to open",
        _ => return None,
    };
    let tab = if tab.is_empty() {
        "no tab".to_string()
    } else {
        format!("tab {tab}")
    };
    let kept = if kept { "kept the tap" } else { "kept nothing" };
    Some(format!(
        "{device} tapped a push for {tab}: the page {outcome}; its service worker ({worker}) {kept}"
    ))
}

/// The line for `device`'s tap said and kept in the phone log in `dir`
/// (`/api/me`'s, the state directory's); false when `header` names no
/// outcome.
pub fn log_in(dir: &Path, device: &str, header: &str) -> bool {
    let Some(text) = line(device, header) else {
        return false;
    };
    super::log::said_in(dir, &text);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_outcome_is_a_line_and_anything_else_none() {
        assert_eq!(
            line("phone", "tab=7&kept=yes&worker=abc123&did=opened").as_deref(),
            Some(
                "phone tapped a push for tab 7: the page opened the tab; its service worker (abc123) kept the tap"
            )
        );
        assert_eq!(
            line("phone", "tab=5&kept=no&worker=a%2Bb&did=drawer").as_deref(),
            Some(
                "phone tapped a push for tab 5: the page showed the drawer, since the tab isn't open any more; its service worker (a+b) kept nothing"
            )
        );
        assert!(
            line("phone", "tab=7&did=old")
                .unwrap()
                .contains("over a minute before")
        );
        assert!(
            line("phone", "tab=&kept=no&did=nothing").unwrap().contains(
                "for no tab: the page found no tab to open; its service worker (unknown)"
            )
        );
        assert_eq!(line("phone", "tab=7&did=other"), None);
        assert_eq!(line("phone", ""), None);
    }

    #[test]
    fn a_value_keeps_only_what_a_tab_or_build_holds() {
        let said = line("phone", "tab=7%0Afake&kept=yes&worker=x%20y&did=opened").unwrap();
        assert!(said.contains("for tab 7fake:"), "{said}");
        assert!(said.contains("worker (xy)"), "{said}");
    }
}

//! What the browser view's address bar does with what you typed: an
//! address goes to it, through the same check every address the view
//! opens passes (`super::check_address`, so a refused one is said rather
//! than searched for), and words that aren't an address are searched for
//! with Settings' `browser_search`, a search page's address holding `%s`
//! where the words go, DuckDuckGo's unless you choose another.

use crate::settings::{self, Key};

/// The search page used when the setting holds none that takes words.
pub const DUCKDUCKGO: &str = "https://duckduckgo.com/?q=%s";

/// Where Enter in the address bar goes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Go {
    /// To this address.
    Address(String),
    /// To this search page, for the words typed.
    Search(String),
}

impl Go {
    pub fn url(&self) -> &str {
        match self {
            Go::Address(u) | Go::Search(u) => u,
        }
    }
}

/// Whether `text` reads as an address rather than words: one word, with a
/// scheme, a dot or a port, or `localhost`.
fn looks_like_address(text: &str) -> bool {
    // With a scheme it is an address whatever it holds, so a refused one
    // is said rather than sent to the search page.
    if text.contains("://")
        || text
            .split_once(':')
            .is_some_and(|(s, _)| matches!(s, "file" | "chrome" | "javascript" | "data" | "about"))
    {
        return true;
    }
    if text.split_whitespace().nth(1).is_some() {
        return false;
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or("");
    text.contains("://")
        || host.contains('.')
        || host == "localhost"
        || host.starts_with("localhost:")
        || host
            .rsplit_once(':')
            .is_some_and(|(_, p)| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// Where `text` goes with `search` the search page's address: an address,
/// a search for words, or why neither.
pub fn go(text: &str, search: &str) -> Result<Go, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("Type an address or words to search for".into());
    }
    if looks_like_address(text) {
        // This computer is reached over http://, as a browser takes it.
        let local = ["localhost", "127.0.0.1"].iter().any(|h| {
            text.strip_prefix(h)
                .is_some_and(|r| r.is_empty() || r.starts_with([':', '/']))
        });
        let text = if local {
            format!("http://{text}")
        } else {
            text.to_string()
        };
        return super::check_address(&text).map(Go::Address);
    }
    if !search.contains("%s") {
        return Err(format!(
            "Settings' browser_search ({search}) needs %s where the words go"
        ));
    }
    let words: String = url::form_urlencoded::byte_serialize(text.as_bytes()).collect();
    let url = search.replacen("%s", &words, 1);
    super::check_address(&url)
        .map(Go::Search)
        .map_err(|e| format!("Settings' browser_search can't be used: {e}"))
}

/// The search page Settings' `browser_search` names, as it is now; one
/// without `%s` is kept as written, so searching says what is wrong with
/// it rather than going elsewhere.
pub fn search_page() -> String {
    settings::setting(Key::BROWSER_SEARCH)
        .and_then(|v| v.as_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DUCKDUCKGO.to_string())
}

/// The search engine's name for the address bar's hint, from its host
/// (`duckduckgo.com` is DuckDuckGo's, else the host itself).
pub fn search_name(search: &str) -> String {
    let host = url::Url::parse(&search.replace("%s", "x"))
        .ok()
        .and_then(|u| {
            u.host_str()
                .map(|h| h.trim_start_matches("www.").to_string())
        })
        .unwrap_or_default();
    match host.as_str() {
        "duckduckgo.com" => "DuckDuckGo".into(),
        "google.com" => "Google".into(),
        "kagi.com" => "Kagi".into(),
        "bing.com" => "Bing".into(),
        _ => host,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_goes_to_it_and_words_are_searched_for() {
        assert_eq!(
            go("github.com/acme", DUCKDUCKGO),
            Ok(Go::Address("https://github.com/acme".into()))
        );
        assert_eq!(
            go("localhost:3000", DUCKDUCKGO),
            Ok(Go::Address("http://localhost:3000/".into()))
        );
        assert_eq!(
            go("fork parity rust", DUCKDUCKGO),
            Ok(Go::Search(
                "https://duckduckgo.com/?q=fork+parity+rust".into()
            ))
        );
        assert_eq!(
            go("rust", "https://www.google.com/search?q=%s"),
            Ok(Go::Search("https://www.google.com/search?q=rust".into()))
        );
        assert_eq!(
            go("a&b", DUCKDUCKGO),
            Ok(Go::Search("https://duckduckgo.com/?q=a%26b".into()))
        );
        // An address with a space is still an address.
        assert_eq!(
            go("https://example.com/release notes", DUCKDUCKGO),
            Ok(Go::Address("https://example.com/release%20notes".into()))
        );
    }

    #[test]
    fn a_refused_address_is_said_rather_than_searched() {
        assert!(go("file:///etc/passwd", DUCKDUCKGO).is_err());
        assert!(go("http://example.com", DUCKDUCKGO).is_err());
        assert!(go("   ", DUCKDUCKGO).is_err());
        assert!(go("http://example.com/a b", DUCKDUCKGO).is_err());
        // A search page that can't take the words is said, not replaced.
        assert!(go("rust", "https://example.com/").is_err());
        assert!(go("rust", "http://example.com/?q=%s").is_err());
    }

    #[test]
    fn the_engine_is_named_by_its_host() {
        assert_eq!(search_name(DUCKDUCKGO), "DuckDuckGo");
        assert_eq!(search_name("https://www.google.com/search?q=%s"), "Google");
        assert_eq!(
            search_name("https://search.example.org/?q=%s"),
            "search.example.org"
        );
    }
}

//! The browser view: a web page in the side panel beside a tab's pane,
//! first of all the Claude artifacts the tab's Claude published, which
//! could be seen only in Chrome on the desktop, out of the workspace.
//!
//! The page runs in Chrome, headless, in a profile of its own in
//! Switchboard's state directory (`browser/`, `profile_dir`), never one of
//! yours, which M-p's "Sign in to a site for the browser view" opens in a
//! visible window so you sign in to claude.ai once. The view is an app in
//! a pane (`switchboard browse-view`, `view`), as the behavior map is, run
//! by the server in the side panel (`serve`): it drives Chrome over its
//! DevTools protocol (`cdp`, a small client of its own over the WebSocket
//! the workspace already has), draws each frame of Chrome's screencast as a
//! kitty picture, which Chrome sends only when the page changes, sent to
//! the server on a channel of their own (`frames`), and passes
//! the pane's clicks, wheel and keys to the page. Chrome quits with the
//! view.
//!
//! Only `https://` addresses and `http://localhost` (and `127.0.0.1`) are
//! opened (`check_address`), so nothing reaches a file of yours or Chrome's
//! own pages. The page a tab shows is its `@tab_browse` option, saved with
//! the layout and handed over through an upgrade, which the view reads as
//! it starts and keeps as the page moves on. Behind Settings'
//! `browser_view`, off by default, since it runs another program and loads
//! pages from the network. New with the Rust port.

use std::path::PathBuf;
use std::process::ExitCode;

use crate::settings::{self, Key};

pub mod address;
pub mod cdp;
mod chrome;
pub mod frames;
pub mod header;
pub mod hints;
pub mod serve;
pub mod typing;
pub mod view;
pub mod zoom;

/// What the setting being off says.
pub const OFF: &str = "The browser view is off: turn on \"Browser view\" (browser_view) in Settings to show a page beside the pane";

/// The tab option holding the page a tab's browser view shows.
pub const TAB_BROWSE: &str = "@tab_browse";

/// What the request audit names as asking.
pub const SOURCE: &str = "Browser view";

const USAGE: &str = "Usage: switchboard browse <https://… | http://localhost…>";

/// The Chrome profile the browser view runs in, Switchboard's own.
pub fn profile_dir() -> PathBuf {
    crate::paths::state_dir().join("browser")
}

/// The page "Open a browser in the side panel" starts on, which only it
/// opens: the view's address bar is edited on it.
pub const BLANK: &str = "about:blank";

/// An address the view may open, as Chrome is handed it: `https://` to any
/// host, or `http://` to this computer (`localhost`, `127.0.0.1`), an
/// address with no scheme taken as `https://`; anything else (`file://`,
/// `chrome://`, `javascript:`, ...) refused with why.
pub fn check_address(text: &str) -> Result<String, String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("No address given".into());
    }
    let with_scheme = if text.contains("://") || text.contains(':') && !text.contains('.') {
        text.to_string()
    } else {
        format!("https://{text}")
    };
    let url = url::Url::parse(&with_scheme).map_err(|e| format!("{text} isn't an address: {e}"))?;
    let local = matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"));
    match url.scheme() {
        "https" if url.host_str().is_some_and(|h| !h.is_empty()) => Ok(url.to_string()),
        "http" if local => Ok(url.to_string()),
        "http" => Err(format!(
            "{text} isn't opened: the browser view opens http:// only on this computer (localhost); use https://"
        )),
        scheme => Err(format!(
            "{text} isn't opened: the browser view opens only https:// addresses and http://localhost, not {scheme}:"
        )),
    }
}

/// Where a click on a cell lands on the page, in CSS pixels: the middle
/// of the cell `col`, `row` of the picture (counted from its top left),
/// each cell `cell` device pixels, `scale` device pixels to a CSS pixel.
pub fn click_point(col: u16, row: u16, cell: (u16, u16), scale: f64) -> (f64, f64) {
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let x = (f64::from(col) + 0.5) * f64::from(cell.0) / scale;
    let y = (f64::from(row) + 0.5) * f64::from(cell.1) / scale;
    (x, y)
}

/// `switchboard browse <url>`: the page in the side panel beside the
/// caller's pane, the keys left where they were.
pub fn main(args: Vec<String>) -> ExitCode {
    let [url] = args.as_slice() else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if !settings::is_on(Key::BROWSER_VIEW) {
        eprintln!("{OFF}");
        return ExitCode::FAILURE;
    }
    let url = match check_address(url) {
        Ok(u) => u,
        Err(e) => {
            eprintln!("switchboard browse: {e}");
            return ExitCode::FAILURE;
        }
    };
    if !crate::mux::socket::in_pane() {
        eprintln!("switchboard browse: run it in a Switchboard pane, beside which it opens");
        return ExitCode::FAILURE;
    }
    match crate::mux::socket::ask(&["browse-open", &url]) {
        Ok((0, out, _)) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Ok((_, _, err)) => {
            eprint!("{err}");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("switchboard browse: couldn't ask the workspace: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// `switchboard browse-view`: the view itself, run by the server in the
/// side panel on the page the tab's `@tab_browse` names.
pub fn view_main(args: Vec<String>) -> ExitCode {
    if !args.is_empty() {
        eprintln!(
            "Usage: switchboard browse-view (run by the workspace: M-p's \"Open a page in the side panel\")"
        );
        return ExitCode::from(2);
    }
    view::run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_https_and_this_computers_http_are_opened() {
        assert_eq!(
            check_address("https://claude.ai/artifact/abc").unwrap(),
            "https://claude.ai/artifact/abc"
        );
        assert_eq!(
            check_address("example.com").unwrap(),
            "https://example.com/"
        );
        assert!(check_address("http://localhost:3000/x").is_ok());
        assert!(check_address("http://127.0.0.1:8080").is_ok());
        for refused in [
            "file:///etc/passwd",
            "chrome://settings",
            "javascript:alert(1)",
            "http://example.com",
            "data:text/html,hi",
            "about:blank",
            "ftp://example.com",
            "",
        ] {
            assert!(check_address(refused).is_err(), "{refused} was opened");
        }
    }

    #[test]
    fn a_click_lands_in_the_middle_of_its_cell_in_css_pixels() {
        // 10 by 20 device pixels a cell, two to a CSS pixel.
        assert_eq!(click_point(0, 0, (10, 20), 2.0), (2.5, 5.0));
        assert_eq!(click_point(3, 2, (10, 20), 2.0), (17.5, 25.0));
        // One to one.
        assert_eq!(click_point(1, 1, (8, 16), 1.0), (12.0, 24.0));
    }
}

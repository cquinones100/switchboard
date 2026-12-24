//! Reading things beside your work: the branch's PR description (M-v), its
//! Linear ticket (M-i), any link (the link view), and search everything
//! (M-S-f), with M-r and M-l opening the PR and the ticket in the browser,
//! the PR view saying whether the PR can merge; and M-p's commands for the
//! branch's merge queue and Linear project in the browser (merge-queue.sh,
//! linear-project.sh), its ticket and PR copied (branch-copy.sh), and the
//! image views' cache cleared (image-cache-clear.sh).
//!
//! Under tmux each view was glow and less in a pane split off to the right
//! (tmux/pr-view.sh, ticket-view.sh, link-view.sh); here each is a program
//! of Switchboard's own, `switchboard pr-view`, `ticket-view`, `link-view`
//! and `view <file>`, run in a pane the server splits off the same way and
//! marks (`@pr_view`, `@ticket_view`, `@link_view`), so the key that opened
//! one closes it again. The programs draw Markdown as glow did and page it
//! as less did, so each is built and tested on its own.
//!
//! - `markdown`: Markdown laid out for a terminal, glow-style.json's look.
//! - `mermaid`: flowcharts (with their subgraphs) and sequence diagrams
//!   drawn as text, for the views and Notes.
//! - `pictures`: the pictures and Mermaid diagrams a view draws as
//!   images, where the terminal can show them.
//! - `pager`: less's part: keys, search, resize, links.
//! - `board`: the PR and the ticket as UX 2.0's boards draw them, a column
//!   and a panel beside it.
//! - `follow`: how the PR and ticket views read again what they show.
//! - `again`: M-p's "Read this view again", for the PR, ticket, link,
//!   checks, CI log and image views.
//! - `menu`: a board's menu in the pager (the PR view's `m`).
//! - `pr`: the branch's PR (pr-view.sh, pr-view.js's `prepare`).
//! - `ticket`: a Linear ticket (ticket-view.sh, pr-view.js's `ticket`),
//!   and what a tab's ticket is (`Ticket`): a Linear ticket or project,
//!   or the GitHub issue its branch was started for.
//! - `issue`: a GitHub issue, as the ticket view shows it.
//! - `project`: a Linear project, as the ticket view shows it.
//! - `whole`: a PR and a ticket for a frontend that draws them itself.
//! - `image`: the PR or ticket as GitHub draws it, as pictures in a pane's
//!   place (pr-image.js).
//! - `page`: what a link holds (link-view.sh's `show`, lib/link-view.js).
//! - `search`: search everything's sources (lib/search.js).
//! - `search_box`: M-F's box, its query, source chips and results.
//! - `shown`: the links, images and videos a pane shows, for M-p's link
//!   commands (link-view.sh's `links_of` and `media_of`).
//! - `given`: the links in what you sent each pane's Claude, pasted text
//!   included, which the link commands list too, and in what it answered,
//!   each with when it was seen.
//! - `seen`: when each of a note's links was first seen there, and the
//!   link commands' order, newest first.
//! - `ready`: whether the PR can merge (pr-ready.sh), which the PR view
//!   says, and its failing checks.
//! - `serve`: the server's side: the keys, the boxes, the panes beside.
//! - `file_beside`: `view --beside <file>`, a file's view Claude opens
//!   beside its pane, and how a file's view follows the file on disk.

use std::path::PathBuf;
use std::process::ExitCode;

pub mod again;
pub mod board;
pub mod conversation;
pub mod file_beside;
pub mod follow;
pub mod given;
pub mod image;
pub mod issue;
pub mod menu;
pub mod page;
pub mod pager;
pub mod pictures;
pub mod pr;
pub mod project;
pub mod ready;
pub mod search;
pub mod search_box;
pub mod seen;
pub mod serve;
pub(crate) use serve::{
    LINK_URL, LINK_VIEW, PR_VIEW, TAB_TICKET, TICKET_ID, TICKET_VIEW, VIEW_FOLLOWS, exe,
};
pub mod shown;
pub mod ticket;
pub mod whole;

pub use switchboard_ui::{markdown, mermaid};

use crate::mux::server::ClientId;

/// The names of its commands, as keys.json binds them.
pub mod commands {
    pub const PR_VIEW: &str = "pr-view";
    pub const TICKET_VIEW: &str = "ticket-view";
    pub const OPEN_PR: &str = "open-pr";
    pub const OPEN_REPO: &str = "open-repo";
    pub const OPEN_TICKET: &str = "open-ticket";
    /// The same three, and a link from the pane, in the browser view
    /// beside the pane rather than the desktop's browser.
    pub const OPEN_PR_BESIDE: &str = "open-pr-beside";
    pub const OPEN_REPO_BESIDE: &str = "open-repo-beside";
    pub const OPEN_TICKET_BESIDE: &str = "open-ticket-beside";
    pub const OPEN_LINK_BESIDE: &str = "open-link-beside";
    pub const CHOOSE_TICKET: &str = "choose-ticket";
    pub const FAILING_CHECKS: &str = "failing-checks";
    pub const RESOLVE_CONFLICTS: &str = "resolve-conflicts";
    pub const SEARCH_EVERYTHING: &str = "search-everything";
    pub const SEARCH_TABS: &str = "search-tabs";
    pub const SEARCH_NOTES: &str = "search-notes";
    pub const SEARCH_LINEAR: &str = "search-linear";
    pub const SEARCH_GITHUB: &str = "search-github";
    pub const SEARCH_SLACK: &str = "search-slack";
    pub const READ_LINK: &str = "read-link";
    pub const OPEN_LINK_BEING_READ: &str = "open-link-being-read";
    pub const OPEN_SLACK_MESSAGE: &str = "open-slack-message";
    pub const OPEN_LINK: &str = "open-link";
    pub const COPY_LINK: &str = "copy-link";
    pub const GO_TO_MENTIONED_TAB: &str = "go-to-mentioned-tab";
    pub const COPY_MENTIONED_TAB: &str = "copy-mentioned-tab";
    pub const OPEN_MEDIA: &str = "open-media";
    pub const OPEN_CODE: &str = "open-code";
    pub const BEHAVIOR_MAP: &str = "behavior-map";
    pub const BEHAVIOR_MAP_TOGGLE: &str = "behavior-map-toggle";
    pub const OPEN_MERGE_QUEUE: &str = "open-merge-queue";
    pub const OPEN_LINEAR_PROJECT: &str = "open-linear-project";
    pub const COPY_TICKET_ID: &str = "copy-ticket-id";
    pub const COPY_TICKET_URL: &str = "copy-ticket-url";
    pub const COPY_PR_NUMBER: &str = "copy-pr-number";
    pub const COPY_PR_URL: &str = "copy-pr-url";
    pub const CLEAR_IMAGE_CACHE: &str = "clear-image-cache";
    pub const REFRESH_VIEW: &str = "refresh-view";
    /// The PR view's and the ticket view's own, which M-p lists first while
    /// the view is in front: each the view's name, then what the view
    /// offers on its socket (`pager::Pager::offered`).
    pub const PR_VIEW_READ_AGAIN: &str = "pr-view-read-again";
    pub const PR_VIEW_OPEN: &str = "pr-view-open";
    pub const PR_VIEW_RESOLVE_CONFLICTS: &str = "pr-view-resolve-conflicts";
    pub const PR_VIEW_FAILING_CHECKS: &str = "pr-view-failing-checks";
    pub const PR_VIEW_TAB_PRS: &str = "pr-view-tab-prs";
    pub const TICKET_VIEW_READ_AGAIN: &str = "ticket-view-read-again";
    pub const TICKET_VIEW_OPEN: &str = "ticket-view-open";
}

/// The apps whose own commands M-p lists while one is in front, by the
/// name their commands start with, which `When::InFront` names, and the
/// words M-p puts before each command's (`PR: Read it again`).
pub const IN_FRONT: [(&str, &str); 2] =
    [(commands::PR_VIEW, "PR"), (commands::TICKET_VIEW, "Ticket")];

/// Its commands, for the palette and keys.json, each with its key by
/// default.
pub fn manifest() -> switchboard_plugin_api::Manifest {
    use commands::*;
    switchboard_plugin_api::Manifest::new("views", "")
        .palette(
            PR_VIEW,
            "View the branch's PR description in Claude's place, or close it",
            "The PR is found from the pane's branch, in a fork's upstream too, the copy last read showing while GitHub is asked again, with whether it can merge in its head and m opening its menu. It opens in this pane's place, or in the side panel beside a narrow lone pane in place of what is there. With no PR, it shows the branch's CI on GitHub.",
            &["github", "pr", "panes"],
            Some("M-v"),
        )
        .palette(
            TICKET_VIEW,
            "View the tab's ticket (its Linear ticket or project, or its GitHub issue), with its comments, in Claude's place, or close it",
            "The ticket is one chosen for the tab, else the GitHub issue its branch was started for or the Linear ticket its branch names (repos.json's tickets saying which), else a ticket or project in a name you gave the tab. The copy last read shows while it is asked again, and it opens in this pane's place, or in the side panel beside a narrow lone pane in place of the views there, as M-v does. With none found, you choose one of your Linear tickets and projects.",
            &["linear", "github", "ticket", "panes"],
            Some("M-i"),
        )
        .palette(
            OPEN_PR,
            "Open the branch's PR in the browser",
            "A branch with no PR yet opens its repository instead, and a box says why. The link opens in the Chrome profile browser.json gives GitHub, and what went wrong is said in a box.",
            &["github", "pr", "browser"],
            Some("M-r"),
        )
        .palette(
            OPEN_REPO,
            "Open the repository in the browser",
            "The repository is the one origin names, whatever the branch, opened in the Chrome profile browser.json gives GitHub. When it can't open, a box says why: no git repository, no remote on GitHub or no token.",
            &["github", "repo", "browser"],
            None,
        )
        .palette(
            OPEN_TICKET,
            "Open the tab's ticket in the browser: its Linear ticket or project, or its GitHub issue",
            "The ticket is found as M-i finds it. A GitHub issue opens at once; with a workspace written in linear.json a Linear ticket's link is made at once, and without, Linear is asked where it is.",
            &["linear", "github", "ticket", "browser"],
            Some("M-l"),
        )
        .palette(
            OPEN_PR_BESIDE,
            "Open the branch's PR in a browser in the side panel",
            "The PR M-r opens, shown in the browser view beside the pane rather than the desktop's browser (Settings' browser_view; sign in to GitHub once with \"Sign in to a site for the browser view\", or in the macOS app on the page itself).",
            &["github", "pr", "browser", "side"],
            None,
        )
        .palette(
            OPEN_REPO_BESIDE,
            "Open the repository in a browser in the side panel",
            "The repository \"Open the repository in the browser\" opens, shown in the browser view beside the pane (Settings' browser_view).",
            &["github", "repo", "browser", "side"],
            None,
        )
        .palette(
            OPEN_TICKET_BESIDE,
            "Open the tab's ticket in a browser in the side panel",
            "The ticket M-l opens (its Linear ticket or project, or its GitHub issue), shown in the browser view beside the pane rather than the desktop's browser (Settings' browser_view; sign in to Linear once with \"Sign in to a site for the browser view\", or in the macOS app on the page itself).",
            &["linear", "github", "ticket", "browser", "side"],
            None,
        )
        .palette(
            CHOOSE_TICKET,
            "Choose this tab's ticket or project…",
            "Lists your Linear tickets and projects, most recently created first, and keeps the one chosen as the tab's ticket, which M-i and M-l then open, through a restart too. Esc changes nothing.",
            &["linear", "github", "tabs", "ticket"],
            None,
        )
        .palette(
            FAILING_CHECKS,
            "See the branch's failing checks in a pane beside",
            "Each failing check of the branch's PR (or, with no PR, of the commit GitHub has for the branch) with its description and link, and a GitHub Actions job's last 25 lines of log. The PR view's menu offers it while a check fails.",
            &["github", "pr", "checks"],
            None,
        )
        .palette(
            RESOLVE_CONFLICTS,
            "Type /resolve-conflicts into this tab's Claude",
            "Types it into the tab's Claude and moves you there to press Enter. The PR view's menu offers it while the PR has merge conflicts; a tab reviewing someone else's PR says the conflicts are its author's.",
            &["github", "pr", "merge"],
            None,
        )
        .palette(
            SEARCH_EVERYTHING,
            "Search the open tabs, notes, Linear, GitHub and Slack at once, and read a result beside the pane or go to the tab",
            "Each source's results show as it answers, Slack's through Claude's connector about 15 seconds after the rest; notes are read on this computer and sent nowhere. Ctrl-O opens a result in the browser instead.",
            &["search", "find", "notes"],
            Some("M-F"),
        )
        .palette(
            SEARCH_TABS,
            "Search the open tabs",
            "Opens M-F's search with this source's prefix typed (tab:, note:, linear:, gh:, slack:), so only it is asked. Prefixes can be typed in M-F too, more than one at a time.",
            &["search", "find", "tabs"],
            None,
        )
        .palette(
            SEARCH_NOTES,
            "Search notes",
            "Opens M-F's search with this source's prefix typed (tab:, note:, linear:, gh:, slack:), so only it is asked. Prefixes can be typed in M-F too, more than one at a time.",
            &["search", "find", "notes"],
            None,
        )
        .palette(
            SEARCH_LINEAR,
            "Search Linear",
            "Opens M-F's search with this source's prefix typed (tab:, note:, linear:, gh:, slack:), so only it is asked. Prefixes can be typed in M-F too, more than one at a time.",
            &["linear", "search", "find"],
            None,
        )
        .palette(
            SEARCH_GITHUB,
            "Search GitHub",
            "Opens M-F's search with this source's prefix typed (tab:, note:, linear:, gh:, slack:), so only it is asked. Prefixes can be typed in M-F too, more than one at a time.",
            &["github", "search", "find"],
            None,
        )
        .palette(
            SEARCH_SLACK,
            "Search Slack",
            "Opens M-F's search with this source's prefix typed (tab:, note:, linear:, gh:, slack:), so only it is asked. Prefixes can be typed in M-F too, more than one at a time.",
            &["search", "find", "slack"],
            None,
        )
        .palette(
            READ_LINK,
            "Read a link in a pane beside this one, typed or one this pane shows",
            "A PR or ticket reads as its view lays it out, a Notion page or Google Doc through Claude's connectors, any other page as its main text; over a mission control view, the list holds the view's links, the chosen row's first. It replaces a link read beside before, and beside a narrow lone pane the views there, as M-v does; Ctrl-O opens it in the browser.",
            &["links", "read", "browser"],
            Some("M-u"),
        )
        .reads_view()
        .palette(
            OPEN_LINK_BEING_READ,
            "Open the link being read beside this pane in the browser",
            "The link view anywhere in the tab counts, so it works from any pane there, opening in the Chrome profile browser.json gives the link's site. With no link being read in the tab, a box says so.",
            &["links", "browser"],
            None,
        )
        .palette(
            OPEN_SLACK_MESSAGE,
            "Open the tab's Slack message in the browser",
            "The message is the one last handed to the tab from mission control (Open a tab for it, Send it to a tab, Paste it into a tab or Ask Claude where to send this), or set with switchboard set @tab_slack <link>, kept through a restart. It opens in the Chrome profile browser.json gives slack.com. With none, a box says so.",
            &["slack", "links", "browser"],
            None,
        )
        .palette(
            OPEN_LINK_BESIDE,
            "Open a link from this pane in a browser in the side panel",
            "The list is the links \"Open a link from this pane in the browser\" lists, and the one chosen opens in the browser view beside the pane (https:// and http://localhost alone; Settings' browser_view).",
            &["links", "browser", "side"],
            None,
        )
        .palette(
            OPEN_LINK,
            "Open a link from this pane in the browser, or read it in a pane beside",
            "The list is the links the pane shows and has scrolled past, newest first, or the note's links in the notes pane; over a mission control view, the view's, the chosen row's first. Ctrl-O reads the chosen one beside the pane instead. With no links, a box says so.",
            &["links", "browser"],
            None,
        )
        .reads_view()
        .palette(
            COPY_LINK,
            "Copy a link from this pane to the clipboard, or open it in the browser",
            "The list is the links the pane shows and has scrolled past, newest first, or the note's links in the notes pane; over a mission control view, the view's, the chosen row's first. It goes to your terminal's clipboard and the computer's; Ctrl-O opens it instead.",
            &["links", "copy"],
            None,
        )
        .reads_view()
        .palette(
            GO_TO_MENTIONED_TAB,
            "Go to a tab this pane mentions, or copy its number",
            "Lists the open tabs the pane's text names (tab 15, Tab #3, tabs 3, 5 and 7), newest first, this tab left out (over a mission control view, the view's text names), and goes to the one picked; with one named it goes there at once. Ctrl-O copies its number instead.",
            &["tabs", "links"],
            None,
        )
        .reads_view()
        .palette(
            COPY_MENTIONED_TAB,
            "Copy the number of a tab this pane mentions, or go to it",
            "Lists the open tabs the pane's text names (tab 15, Tab #3, tabs 3, 5 and 7), newest first, this tab left out (over a mission control view, the view's text names), and copies the picked one's number. Ctrl-O goes to it instead.",
            &["tabs", "links", "copy"],
            None,
        )
        .reads_view()
        .palette(
            OPEN_MEDIA,
            "Open an image or video from this pane in its app, or show it in its folder",
            "The list is the picture and video files the pane names that exist, then its links ending in one, newest first; over a mission control view, the view's links to one and, on Slack, its threads' files. A link opens in the browser, and Ctrl-O shows a file in its folder. With none, a box says so.",
            &["links", "image", "video", "media"],
            None,
        )
        .reads_view()
        .palette(
            OPEN_CODE,
            "Open a file from this pane in the side panel",
            "The list is the files the pane names that exist, newest first, a path:line opening at that line; typing searches the repository's files too. The file opens read-only in the side panel beside a narrow lone pane, else in the pane's place, with Vim's keys and the diff's colors, following its changes on disk; q closes it.",
            &["files", "navigate"],
            None,
        )
        .palette(
            BEHAVIOR_MAP,
            "Show this tab's behavior map",
            "The map Claude records with /switchboard:behavior-map in the pane's folder: the outcome, the behaviors and how they relate, the current one lit and each status its own shape and color, drawn as a picture where the terminal takes them. j and k choose a behavior and Enter shows its details; h and l step through the history and G goes back to the latest. It opens in the side panel beside a narrow lone pane, else in the pane's place, and follows the history as Claude records it.",
            &["claude", "panes", "tdd"],
            None,
        )
        .listed(switchboard_plugin_api::When::on(&["behavior_map"]))
        .palette(
            BEHAVIOR_MAP_TOGGLE,
            "Open or close this tab's behavior map",
            "With a behavior map open in the tab, for any folder, it closes, whichever pane has the keys; otherwise the map of the pane's folder opens, in the side panel beside a narrow lone pane, else in the pane's place. The top bar shows the key while the tab has a map, lit while one is open.",
            &["claude", "panes", "tdd"],
            Some("M-m"),
        )
        .listed(switchboard_plugin_api::When::on(&["behavior_map"]))
        .palette(
            OPEN_MERGE_QUEUE,
            "Open the repository's merge queue in the browser",
            "The queue is the one for the branch's PR's base branch, else for the repository's default branch when the branch has no PR. When it can't be found, a box says why.",
            &["github", "merge", "browser"],
            None,
        )
        .palette(
            OPEN_LINEAR_PROJECT,
            "Open the branch's Linear project in the browser",
            "Linear is asked which project the branch's ticket is in, the ID taken from the branch's name, else the tab's. A ticket in no project, or no ticket at all, is said in a box.",
            &["linear", "project", "browser"],
            None,
        )
        .palette(
            COPY_TICKET_ID,
            "Copy the branch's ticket ID",
            "The ticket is found as M-i finds it: a GitHub issue is copied as its number (#12), a Linear ticket as its ID. A box says what was copied, or that there is no ticket.",
            &["linear", "github", "ticket", "copy"],
            None,
        )
        .palette(
            COPY_TICKET_URL,
            "Copy the branch's ticket URL",
            "The ticket is found as M-i finds it. A GitHub issue's link is made at once; a Linear ticket's from the workspace written in linear.json, else asked of Linear. A box says what was copied, or that there is no ticket.",
            &["linear", "github", "ticket", "copy"],
            None,
        )
        .palette(
            COPY_PR_NUMBER,
            "Copy the branch's PR number",
            "The PR is asked of GitHub by the pane's branch, a fork's upstream included. A box says what was copied, or that the branch has no pull request.",
            &["github", "pr", "copy"],
            None,
        )
        .palette(
            COPY_PR_URL,
            "Copy the branch's PR URL",
            "The PR is asked of GitHub by the pane's branch, a fork's upstream included, and its GitHub link taken. A box says what was copied, or that the branch has no pull request.",
            &["github", "pr", "copy"],
            None,
        )
        .palette(
            REFRESH_VIEW,
            "Read this view again: the PR, ticket, link, checks, CI log or image view in front or beside",
            "Acts on the focused pane when it is one of these views, else on the one in its tab, the focus staying where it is; it is listed only when there is one, and while its service (GitHub or Linear) is on. The view reads again as r makes it, the copy shown, and where you were in it, staying until the new one is read, and says why when it can't be read.",
            &["views", "refresh", "reload", "reread"],
            None,
        )
        .palette(
            PR_VIEW_READ_AGAIN,
            "Read it again",
            "The PR view in front reads its PR from GitHub again, as r does, saying so as it reads and why when it can't, the copy shown staying until the new one is read. Listed first in M-p while the PR view is in front.",
            &["github", "pr", "refresh"],
            None,
        )
        .in_front(PR_VIEW, Some("r"))
        .palette(
            PR_VIEW_OPEN,
            "Open it on GitHub",
            "The PR view in front opens its PR's page (a branch with no PR, the branch's) in the Chrome profile browser.json gives GitHub, as its menu's first entry does. Listed first in M-p while the PR view is in front.",
            &["github", "pr", "browser"],
            None,
        )
        .in_front(PR_VIEW, None)
        .palette(
            PR_VIEW_RESOLVE_CONFLICTS,
            "Type /resolve-conflicts into this tab's Claude",
            "As the PR view's menu offers it while its PR has merge conflicts: typed into the tab's Claude, and you are moved there to press Enter. Listed first in M-p while the PR view in front shows conflicts.",
            &["github", "pr", "merge"],
            None,
        )
        .in_front(PR_VIEW, None)
        .palette(
            PR_VIEW_FAILING_CHECKS,
            "See the failing checks",
            "As the PR view's menu offers it while a check fails: each failing check in a pane beside, with a GitHub Actions job's last lines of log. Listed first in M-p while the PR view in front shows a failing check.",
            &["github", "pr", "checks"],
            None,
        )
        .in_front(PR_VIEW, None)
        .palette(
            PR_VIEW_TAB_PRS,
            "Show another of this tab's PRs",
            "As the PR view's menu offers it while the tab has opened several PRs: the picker of them, the one picked shown. Listed first in M-p while such a PR view is in front.",
            &["github", "pr", "tabs"],
            None,
        )
        .in_front(PR_VIEW, None)
        .palette(
            TICKET_VIEW_READ_AGAIN,
            "Read it again",
            "The ticket view in front reads its ticket again from Linear or GitHub, as r does, saying so as it reads and why when it can't, the copy shown staying until the new one is read. Listed first in M-p while the ticket view is in front.",
            &["linear", "github", "ticket", "refresh"],
            None,
        )
        .in_front(TICKET_VIEW, Some("r"))
        .palette(
            TICKET_VIEW_OPEN,
            "Open it in Linear or on GitHub",
            "The ticket view in front opens its ticket's page (a GitHub issue's, a Linear ticket's or project's), as o does, in the Chrome profile browser.json gives the site. Listed first in M-p while the ticket view is in front.",
            &["linear", "github", "ticket", "browser"],
            None,
        )
        .in_front(TICKET_VIEW, Some("o"))
        .palette(
            CLEAR_IMAGE_CACHE,
            "Clear the PR and ticket image cache: the pictures, stylesheet and pages the image views keep",
            "After a yes, everything under the image views' caches goes, the text last read included, so the next image view fetches and draws again. With Settings' \"Cache PR and ticket images\" off, nothing is kept anyway.",
            &["pr", "ticket", "images", "cache"],
            None,
        )
}

/// What the views' work off the server's task reports back.
#[derive(Debug)]
pub enum ViewsEvent {
    /// Something to say on a client: why a link couldn't be opened.
    Say { client: ClientId, text: String },
    /// The tabs with a behavior map, as a look found them; `None` when it
    /// failed.
    Maps(Option<std::collections::HashSet<crate::mux::TabId>>),
    /// A link to open on a client, from a task that found it.
    /// A link to open, in the browser view beside the pane when `beside`.
    Open {
        client: ClientId,
        url: String,
        beside: bool,
    },
    /// Where a link is opening, read off the server's task: said until
    /// the browser comes to the front.
    Opening { client: ClientId, words: String },
    /// A link opened: whether the browser came to the front, or why it
    /// couldn't open; `words` is what was said meanwhile.
    Opened {
        client: ClientId,
        words: String,
        shown: Result<bool, String>,
    },
    /// Something to copy to a client's clipboard, and say it was.
    Copy { client: ClientId, text: String },
    /// M-F's box asks sources for a query (`search_box`), the Tabs
    /// source leaving out `pane`'s tab.
    Ask {
        client: ClientId,
        search: u64,
        query: String,
        sources: Vec<search::Source>,
        pane: Option<crate::mux::PaneId>,
    },
    /// M-F's chips set: the sources turned off, kept for the next M-F.
    Chips { off: Vec<search::Source> },
    /// A search's source answered.
    Found {
        client: ClientId,
        search: u64,
        source: search::Source,
        rows: Vec<search::Found>,
    },
}

/// What the server keeps for the views: the links in what you sent each
/// pane's Claude and in what it answered, and when each note's links were
/// first seen; and which tabs have a behavior map. A search's rows are its box's (`search_box`).
#[derive(Default)]
pub struct Views {
    pub(crate) given: given::Given,
    pub(crate) seen: seen::Seen,
    pub(crate) maps: crate::behavior_map::look::Maps,
}

/// The program's directory argument, else where it runs.
fn dir_arg(arg: Option<&String>) -> PathBuf {
    match arg {
        Some(d) if !d.is_empty() => PathBuf::from(d),
        _ => std::env::current_dir().unwrap_or_else(|_| crate::paths::home()),
    }
}

/// `switchboard view <file.md>`: a Markdown file, paged, read again as it
/// changes on disk; `view --beside <file.md>`, the same opened beside the
/// pane it runs in (`file_beside`); `view --log
/// <file>`, a CI job's log kept by the CI view, paged from its end, as
/// mission control's "Read the failing log" showed it with `less +G`, or
/// `view --log +<line> <file>` from that line (its failing step's first);
/// `view +<line> <file>`, any file as plain text from that line, as the
/// diff's `gf` opens one it doesn't change.
pub fn view_main(args: Vec<String>) -> ExitCode {
    if let Some(job) = JobLog::of(&args) {
        return job.run();
    }
    if let [flag, at, file] = args.as_slice()
        && flag == "--log"
        && let Some(line) = at.strip_prefix('+').and_then(|n| n.parse().ok())
    {
        // `readable` keeps the log's lines where they were, so the line
        // numbered in the CI view is the one shown.
        let content = match std::fs::read_to_string(file) {
            Ok(log) => pager::Content::Text {
                text: crate::sources::ciboard::readable(&log),
                line,
            },
            Err(e) => pager::Content::Failed(format!("Couldn't read {file}: {e:#}")),
        };
        return pager::run(content, None, None);
    }
    if let [at, file] = args.as_slice()
        && let Some(line) = at.strip_prefix('+').and_then(|n| n.parse().ok())
    {
        let content = match std::fs::read_to_string(file) {
            Ok(text) => pager::Content::Text { text, line },
            Err(e) => pager::Content::Failed(format!("Couldn't read {file}: {e:#}")),
        };
        return pager::run(content, None, None);
    }
    if let [flag, file] = args.as_slice()
        && flag == "--log"
    {
        let content = match std::fs::read_to_string(file) {
            Ok(log) => pager::Content::Log(crate::sources::ciboard::readable(&log)),
            Err(e) => pager::Content::Failed(format!("Couldn't read {file}: {e:#}")),
        };
        return pager::run(content, None, None);
    }
    if let [flag, file] = args.as_slice()
        && flag == "--beside"
    {
        return view_beside(file);
    }
    let [file] = args.as_slice() else {
        eprintln!(
            "Usage: switchboard view <file.md> | --beside <file.md> | --log [+<line>] <file> | --log [+<line>] --repo <owner/name> --job <id> | +<line> <file>"
        );
        return ExitCode::from(2);
    };
    let markdown = |text| pager::Content::Markdown {
        text,
        place: "the file in a Mermaid viewer".into(),
    };
    let content = match std::fs::read_to_string(file) {
        Ok(text) => markdown(text),
        Err(e) => pager::Content::Failed(format!("Couldn't read {file}: {e:#}")),
    };
    let changes = file_beside::follow_file(std::path::Path::new(file), markdown);
    pager::run_local_with(content, changes)
}

/// `view --beside <file>`: the file's view in the side panel beside this
/// pane, asked of the workspace (`file_beside`).
fn view_beside(file: &str) -> ExitCode {
    if !crate::mux::socket::in_pane() {
        eprintln!("switchboard view: --beside runs in a Switchboard pane, beside which it opens");
        return ExitCode::FAILURE;
    }
    match crate::mux::socket::ask(&["view-beside", file]) {
        Ok((0, out, _)) => {
            print!("{out}");
            ExitCode::SUCCESS
        }
        Ok((_, _, err)) => {
            eprint!("{err}");
            ExitCode::FAILURE
        }
        Err(e) => {
            eprintln!("switchboard view: couldn't ask the workspace: {e:#}");
            ExitCode::FAILURE
        }
    }
}

/// `view --log [+<line>] --repo <owner/name> --job <id>`: a CI job's log
/// that follows (`follow::start_when_asked`), as mission control's CI log
/// reads it: the copy the CI lookup kept, else GitHub's first, and GitHub's
/// on each read after, on r and on `reread`, the copy shown staying when
/// GitHub can't give one.
struct JobLog {
    repo: String,
    job: String,
    line: Option<usize>,
}

impl JobLog {
    fn of(args: &[String]) -> Option<JobLog> {
        let mut args = args.iter().map(String::as_str);
        if args.next()? != "--log" {
            return None;
        }
        let (mut repo, mut job, mut line) = (None, None, None);
        while let Some(arg) = args.next() {
            match arg {
                "--repo" => repo = Some(args.next()?.to_string()),
                "--job" => job = Some(args.next()?.to_string()),
                at => line = Some(at.strip_prefix('+')?.parse().ok()?),
            }
        }
        Some(JobLog {
            repo: repo?,
            job: job?,
            line,
        })
    }

    fn run(self) -> ExitCode {
        let JobLog { repo, job, line } = self;
        let kept = std::fs::read_to_string(crate::sources::ciboard::log_file(&job)).ok();
        let content = move |copy: &serde_json::Value| {
            let text = crate::sources::ciboard::readable(copy.as_str().unwrap_or_default());
            match line {
                Some(line) => pager::Content::Text { text, line },
                None => pager::Content::Log(text),
            }
        };
        let read = move || match crate::util::block_on(crate::sources::ciboard::fetch_log(
            &repo, &job, "CI log",
        )) {
            Ok(Some(log)) => Ok(serde_json::Value::String(log)),
            Ok(None) => Err("GitHub has no log for this job.".to_string()),
            Err(e) => Err(e.to_string()),
        };
        let cached = kept.map(serde_json::Value::String);
        let initial = match &cached {
            Some(copy) => content(copy),
            None => pager::Content::Loading("Reading the log...".into()),
        };
        pager::run_following(initial, follow::start_when_asked(cached, read, content))
    }
}

/// `switchboard pr-view [dir]`, `pr-view --checks [dir]` for the PR's
/// failing checks, as the PR view's "See the failing checks" shows them,
/// and `pr-view --pr <owner>/<name>#<n>` for one PR by its number (a tab's
/// current PR from another branch, src/tabs/prs.rs); `--several` first
/// says the tab follows several PRs, for the menu's "Show another of this
/// tab's PRs".
pub fn pr_view_main(mut args: Vec<String>) -> ExitCode {
    if args.first().is_some_and(|a| a == "--several") {
        args.remove(0);
        pr::SEVERAL.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    if args.first().is_some_and(|a| a == "--checks") {
        return ready::checks_main(dir_arg(args.get(1)));
    }
    if args.first().is_some_and(|a| a == "--pr") {
        let pr = args.get(1).and_then(|a| crate::tabs::prs::TabPr::parse(a));
        let Some(crate::tabs::prs::TabPr {
            number,
            repo: Some(repo),
        }) = pr
        else {
            eprintln!(
                "Usage: switchboard pr-view [dir] | --checks [dir] | --pr <owner>/<name>#<n>"
            );
            return ExitCode::from(2);
        };
        return pr::main_numbered(repo, number);
    }
    pr::main(dir_arg(args.first()))
}

/// `switchboard ticket-view [dir|ID|project:<id>|owner/repo#n]`, or
/// `--ticket <ID|project:<id>|owner/repo#n>`: a Linear
/// ticket, a Linear project or a GitHub issue; a directory's ticket as its
/// branch and repos.json's `tickets` give it.
pub fn ticket_view_main(args: Vec<String>) -> ExitCode {
    // `--ticket <arg>` (what the server passes): that ticket, never a
    // directory of the same name.
    if let [flag, arg] = args.as_slice()
        && flag == "--ticket"
    {
        return match crate::tickets::Ticket::parse(arg) {
            Some(found) => crate::tickets::Ticket::view(found),
            None => ticket::main(None),
        };
    }
    let arg = args.first().cloned().unwrap_or_default();
    let given =
        crate::tickets::Ticket::parse(&arg).filter(|_| !std::path::Path::new(&arg).is_dir());
    let dir = dir_arg(args.first());
    let kept = crate::tickets::kept_known(&dir);
    match given.or_else(|| crate::tickets::of_dir(&dir, kept)) {
        Some(found) => crate::tickets::Ticket::view(found),
        None => ticket::none(crate::tickets::none_words(
            &dir,
            crate::tickets::none_in_branch_words(kept),
        )),
    }
}

/// `switchboard link-view <url>`.
pub fn link_view_main(args: Vec<String>) -> ExitCode {
    let [url] = args.as_slice() else {
        eprintln!("Usage: switchboard link-view <url>");
        return ExitCode::from(2);
    };
    page::main(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn a_job_log_is_named_by_its_repository_and_job() {
        let job = JobLog::of(&args(&[
            "--log", "+40", "--repo", "acme/app", "--job", "77",
        ]))
        .expect("a job's log");
        assert_eq!(
            (job.repo.as_str(), job.job.as_str(), job.line),
            ("acme/app", "77", Some(40))
        );
        let job = JobLog::of(&args(&["--log", "--repo", "acme/app", "--job", "77"])).unwrap();
        assert_eq!(job.line, None);
        for other in [
            &["--log", "/tmp/a.log"][..],
            &["--log", "+3", "/tmp/a.log"],
            &["--log", "--repo", "acme/app"],
            &["notes.md"],
        ] {
            assert!(JobLog::of(&args(other)).is_none(), "{other:?}");
        }
    }
}

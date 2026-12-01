//! The rest of tmux.conf's keys and M-p's commands, the ones that belong to
//! no other part: renaming the tab (tab-name.zsh), mission control opened on
//! one of its views and the notifications (`sidebar.sh mission view:<name>`,
//! `sidebar.sh notices`), how you use Switchboard (habits-report.sh), Claude's
//! last reply sent to another tab (reply-send.sh), local main brought up to
//! date (update-main.sh), Switchboard's setup checked or run a part at a time
//! (repo-update.sh's `setup-check` and `setup-part`), the Calendar and Slack
//! tabs (loop-tab.sh), a PR or ticket opened by number (pr-open.zsh,
//! ticket-open.zsh), the AWS login (aws-login.sh), a tab by number in a box (tab-goto.sh),
//! `C-w` then h, j, k or l between panes (tmux.conf's `window-nav` table),
//! and M-/, mission control's Keys view (`sidebar.sh mission view:keys`).
//!
//! What each does is said by its `Command`, as the other parts' are, so the
//! palette lists them with tmux.conf's descriptions and tags; `serve` puts
//! them on the server, with the keys that change what a key does there
//! (Alt-arrows with pane_arrows off or the diff or Notes in front, the
//! characters Option types where it isn't Alt).
//!
//! - `text`: a box of lines to read, scrolled with j and k, for what a
//!   command has to show at length (the habits report, setup's output).
//! - `naming`: what a new tab is called, asked after M-t and M-n
//!   (tab-name.zsh).
//! - `serve`: the server's side.

mod naming;
pub mod serve;
pub mod text;

use std::sync::LazyLock;

use regex::Regex;

pub use serve::{Extras, KeyFate};

use crate::mission::ViewId;
use switchboard_plugin_api::{Manifest, When};

/// The names of the commands, as keys.json binds them: each with its key in
/// tmux.conf, or none for one in the palette alone.
pub mod commands {
    pub const RENAME_TAB: &str = "rename-tab";
    pub const GO_TO_TAB: &str = "go-to-tab";
    pub const PANE_NAV: &str = "pane-nav";
    /// "Mission control: <view>", `mission-<slug>` for each built-in view.
    pub const MISSION: &str = "mission-";
    /// The same for each plugin's view, made at run time.
    pub const MISSION_PLUGIN: &str = "mission-plugin:";
    pub const NOTIFICATIONS: &str = "notifications";
    pub const HABITS: &str = "habits-report";
    pub const SEND_REPLY: &str = "send-reply";
    pub const UPDATE_MAIN: &str = "update-main";
    pub const UPDATE_TARGET: &str = "update-target";
    pub const CHECK_SETUP: &str = "check-setup";
    pub const SETUP_PART: &str = "setup-part";
    pub const OPEN_PR_NUMBER: &str = "open-pr-number";
    pub const OPEN_TICKET_ID: &str = "open-ticket-id";
    pub const AWS_LOGIN: &str = "aws-login";
    pub const KEYS: &str = "keys-view";
    pub const SIDEBAR_REPO: &str = "sidebar-repo";
    pub const SIDEBAR_ALL: &str = "sidebar-all";
    pub const SIDEBAR_SELECT: &str = "sidebar-select";
    pub const TAB_TRAIL: &str = "tab-trail";
    pub const MISSION_VIEWS: &str = "mission-views";
    pub const DEFAULT_WIDTH: &str = "default-width";
    pub const SIDEBAR_DEFAULT_WIDTH: &str = "sidebar-default-width";
}

use commands::*;

/// The commands, a "Mission control: <view>" for each built-in view in
/// mission control's order among them, and a family of them for the
/// plugins' views. The Merge queues view became the Landing view, the
/// Closed view Reopen and the Sessions view a part of Usage; a binding to
/// an old name in keys.json still opens it.
pub fn manifest() -> Manifest {
    let manifest = Manifest::new("extras", "")
        .palette(
            RENAME_TAB,
            "Rename the tab",
            "Typed in a box that starts from the name it has, its PR number kept in front. An empty name gives the tab its own name back.",
            &["tabs", "name"],
            None,
        )
        .prefix_key(",")
        .palette(
            GO_TO_TAB,
            "Go to a tab by its number, typed in a box",
            "Its number typed in a box. A number past the last tab, or 0, is said to have no tab.",
            &["tabs", "navigate"],
            None,
        )
        .palette(
            PANE_NAV,
            "Then h, j, k or l: move to the pane on that side, as C-w does in Vim",
            "C-w twice sends one C-w to the pane. In Vim, the diff and Notes, C-w is theirs; Settings' \"C-w then h, j, k or l moves between panes\" (ctrl_w_panes) off leaves it to every pane.",
            &["panes", "navigate"],
            Some("C-w"),
        )
        .listed(When::Never);
    let formerly = |view: ViewId| match view {
        ViewId::LANDING => &["mission-merge-queues"][..],
        ViewId::REOPEN => &["mission-closed"],
        ViewId::USAGE => &["mission-sessions"],
        _ => &[],
    };
    let manifest = ViewId::BUILT_IN.iter().fold(manifest, |m, view| {
        m.palette(
            &format!("{MISSION}{}", view.slug()),
            &view.about(),
            view.detail(),
            view.tags(),
            None,
        )
        .listed(When::View(view.slug()))
        .in_mission(When::Always)
        .formerly(formerly(*view))
    });
    let plugin = ViewId::plugin("{}");
    manifest
        .palette(MISSION_PLUGIN, &plugin.about(), plugin.detail(), plugin.tags(), None)
        .in_mission(When::Always)
        .palette(
            NOTIFICATIONS,
            "Go to the notifications, in the sidebar or the Notifications view",
            "The Notifications window, each one whole, Enter opening its actions. With Settings' \"Notifications window\" (notice_list) off, the sidebar's cursor goes to the first one instead.",
            &["sidebar", "notifications"],
            Some("M-O"),
        )
        .palette(
            HABITS,
            "How you use Switchboard: the keys, M-p commands and views you use most, and the suggestions now",
            "Counted on this computer alone, never sent, while Settings' \"Suggestions from how you work\" (habits) is on. Shown in a box that j and k scroll and any other key closes.",
            &["help", "habits", "report"],
            None,
        )
        .palette(
            SEND_REPLY,
            "Send Claude's last reply to another tab",
            "Read from this tab's transcript and pasted, without Enter, into the Claude of a tab you pick, which comes to the front to add to it. Said when this tab runs no Claude or it hasn't replied.",
            &["claude", "reply", "tabs"],
            None,
        )
        .palette(
            UPDATE_MAIN,
            "Update local main to origin's, without switching branches",
            "Runs switchboard update-main in the pane's repository, which only fast-forwards and leaves a checkout with uncommitted changes as it is. What it did shows in a box.",
            &["git", "main", "sync"],
            None,
        )
        .palette(
            UPDATE_TARGET,
            "Bring a target branch up to date with the default branch, under its landing lock",
            "Picks one of the pane's repository's local branches other than its default one, then opens a tab in its main clone running switchboard update-target: under the branch's landing lock it merges origin's default branch into origin's branch, runs the repository's tests and pushes it. A conflict or failing tests leave the merge in its worktree for you, marked red in the Landing view. A landing on the default branch opens the same tab by itself for the branches items land on while Settings' \"Target branches follow the default branch\" (target_follows_default) is on.",
            &["git", "autopilot", "sync"],
            None,
        )
        .palette(
            CHECK_SETUP,
            "Check Switchboard's setup: say what isn't in place, changing nothing",
            "Runs switchboard setup --check, asking nothing, and shows what each part would change in a box.",
            &["switchboard", "setup"],
            None,
        )
        .palette(
            SETUP_PART,
            "Run a part of Switchboard's setup, or only check it",
            "Lists the parts switchboard setup --parts names and every part at once, Tab marking several, then asks whether to run them or only check them. What it printed shows in a box.",
            &["switchboard", "setup"],
            None,
        )
        .palette(
            OPEN_PR_NUMBER,
            "Open a PR in the browser by number or URL",
            "Typed in a box that starts with the clipboard's PR; empty is this tab's PR, and a bare number is one of the pane's repository. Then the browser, or a new tab working on it (wtpr). Needs GitHub.",
            &["github", "pr", "browser"],
            None,
        )
        .palette(
            OPEN_TICKET_ID,
            "Open a Linear ticket in the browser by ID, number or URL",
            "Typed in a box that starts with the clipboard's ticket; empty is this tab's, and a bare number takes the team key of the branch's ticket. Then the browser, or a new tab running wt. Needs Linear.",
            &["linear", "ticket", "browser"],
            None,
        )
        .palette(
            AWS_LOGIN,
            "Log in to AWS (aws sso login) in your Chrome profile",
            "Runs switchboard aws-login in a pane beside yours, logging in to the one [sso-session] in ~/.aws/config; the pane stays until a key, so its code can be read. Needs the AWS CLI.",
            &["aws", "login", "sso"],
            None,
        )
        .palette(
            KEYS,
            "Every key, by what it is about, with / to filter",
            "Mission control's Keys view: the workspace's keys by their first tag, then the sidebar's, mission control's, the boxes', the diff's and Notes', then those only through M-p; Enter presses a workspace key and ? finds one by pressing it. A board with a heatmap of the Alt keys pressed this week. Settings' \"Keys\" (view_keys) off hands M-/ to the pane.",
            &["help", "keys"],
            Some("M-/"),
        )
        // Off, the Keys view's key goes on to the pane instead.
        .in_mission(When::on(&["view_keys"]))
        .palette(
            SIDEBAR_REPO,
            "Filter the sidebar to a repository",
            "Picks one of the repositories your tabs are in, a worktree counting as its main clone. Every other repository's tabs go under Other repos at the bottom, folded to one line of their marks until Enter or a click opens it, and M-a and M-A pass them by. Kept across restarts. Settings' \"Sidebar repository filter\" (sidebar_repo_filter).",
            &["sidebar", "tabs"],
            Some("M-R"),
        )
        .listed(When::on(&["sidebar_repo_filter"]))
        .palette(
            SIDEBAR_ALL,
            "Show every repository's tabs in the sidebar",
            "Clears the sidebar's repository filter, every tab back in the group of what it is doing, as a click on the filter's chip does.",
            &["sidebar", "tabs"],
            None,
        )
        .listed(When::on(&["sidebar_repo_filter"]))
        .palette(
            SIDEBAR_SELECT,
            "Select several tabs in the sidebar",
            "v in the sidebar; Space or a click selects each, Enter opens what to do with them. The focus goes into the sidebar with the tab in front selected, and Close these tabs asks once before closing them all. Settings' \"Select several tabs\" (sidebar_select).",
            &["sidebar", "tabs"],
            None,
        )
        .listed(When::on(&["sidebar_select"]))
        .palette(
            TAB_TRAIL,
            "Back and forward: every tab and view you visited, to go straight to one",
            "The menu a right click on the sidebar's ← or → opens: the tabs forward, the one you are on, then the tabs back, each with its steps away; a choice goes there as that many M-{ or M-} would. Settings' \"M-{ and M-} go back and forward\" (tab_back_forward).",
            &["tabs", "navigate", "history"],
            None,
        )
        .listed(When::on(&["tab_back_forward"]))
        .in_mission(When::Always)
        .palette(
            MISSION_VIEWS,
            "Mission control's views by group, to open one",
            "The menu a right click on the sidebar's ⊞ opens: each view that is on, by group, the Tabs view with how many tabs need you; a choice opens mission control on it.",
            &["mission", "views"],
            None,
        )
        .in_mission(When::Always)
        .palette(
            DEFAULT_WIDTH,
            "Use the default width for this tab's lone pane",
            "A drag of a lone pane's right edge, or the pane resize keys in a tab with one pane or panes stacked one above another, gives that tab a width of its own, kept through restarts; this clears it, the pane taking Settings' \"Widest a lone pane gets\" (lone_pane_width) again.",
            &["tabs", "panes", "width"],
            None,
        )
        .palette(
            SIDEBAR_DEFAULT_WIDTH,
            "Use the sidebar's default width",
            "A drag of the sidebar's edge, or the pane resize keys while it has them, gives the sidebar a width of its own, kept through restarts, which mission control's list of views in its place shares; this clears it, the sidebar taking sidebar.json's width again, as its own menu's \"Use the default width\" does. Settings' \"Resize the sidebar by dragging or the pane resize keys\" (sidebar_resize).",
            &["sidebar", "width"],
            None,
        )
        // The sidebar's width, which mission control's list shares.
        .in_mission(When::Always)
}

/// The view a "Mission control: <view>" command opens.
pub fn view_named(name: &str) -> Option<ViewId> {
    if let Some(plugin) = name.strip_prefix(MISSION_PLUGIN) {
        return Some(ViewId::plugin(plugin));
    }
    let slug = name.strip_prefix(MISSION)?;
    ViewId::BUILT_IN.iter().copied().find(|v| v.slug() == slug)
}

// ── What the keys read ──────────────────────────────────────────────────────

/// Whether a pane's program is Vim or Neovim, which takes `C-w` for its own
/// windows: tmux.conf's `is_vim`, `ps -o comm` matched against
/// `^(\S+/)?g?(view|n?vim?x?)(diff)?$`, here on the program's name alone.
pub fn is_vim(command: &str) -> bool {
    static VIM: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^(\S+/)?g?(view|n?vim?x?)(diff)?$").unwrap());
    VIM.is_match(&command.to_lowercase())
}

/// Whether a pane's program is the diff or Notes (`switchboard diff`,
/// `switchboard notes`, by their arguments), which take `C-w` and the
/// M-arrows to move between their own windows and ask for the pane beside
/// them at their edges, as Neovim with vim-tmux-navigator did when both ran
/// in it. Vim itself takes only `C-w` (`is_vim`): no navigator of
/// Switchboard's runs in it to hand the M-arrows back.
pub fn takes_pane_keys(args: &[String]) -> bool {
    let name = |a: &String| a.rsplit('/').next().unwrap_or(a).to_string();
    match args {
        [program, app, rest @ ..] if name(program) == "switchboard" => {
            app == "diff" || (app == "notes" && rest.first().is_none_or(|a| a != "away"))
        }
        _ => false,
    }
}

/// The characters Option+h, j, k and l type on a US layout where the
/// terminal doesn't send Option as Alt (tmux.conf's `˙ ∆ ˚ ¬` bindings).
pub const OPTION_CHARS: [char; 4] = ['˙', '∆', '˚', '¬'];

/// A PR asked for by "Open a PR in the browser" (pr-open.zsh): a GitHub
/// PR's link, or its number in the pane's repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PrTyped {
    Url { url: String, number: u64 },
    Number(u64),
}

/// What was typed for a PR: its URL (as it is) or its number, `#` before it
/// or not; `None` for anything else.
pub fn pr_typed(text: &str) -> Option<PrTyped> {
    static URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^https://github\.com/[^/]+/[^/]+/pull/([0-9]+)([/?#].*)?$").unwrap()
    });
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#?([0-9]+)$").unwrap());
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(m) = URL.captures(&text) {
        return Some(PrTyped::Url {
            number: m[1].parse().ok()?,
            url: text,
        });
    }
    NUMBER
        .captures(&text)
        .and_then(|m| m[1].parse().ok())
        .map(PrTyped::Number)
}

/// A ticket asked for by "Open a Linear ticket in the browser"
/// (ticket-open.zsh): a Linear issue's link, an ID, or a number that takes
/// the team key of the ticket the branch names.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TicketTyped {
    Url { url: String, id: String },
    Id(String),
}

/// What was typed for a ticket, read with `branch_ticket` (the ticket the
/// pane's branch names) for a bare number; what is wrong with it, in words,
/// when it is none of them.
pub fn ticket_typed(text: &str, branch_ticket: Option<&str>) -> Result<TicketTyped, String> {
    static URL: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"^https://linear\.app/[^/]+/issue/([A-Za-z][A-Za-z0-9]*-[0-9]+)([/?#].*)?$")
            .unwrap()
    });
    static ID: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^[A-Za-z][A-Za-z0-9]*-[0-9]+$").unwrap());
    static NUMBER: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^#?([0-9]+)$").unwrap());
    let text: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    if let Some(m) = URL.captures(&text) {
        return Ok(TicketTyped::Url {
            id: m[1].to_uppercase(),
            url: text.clone(),
        });
    }
    if ID.is_match(&text) {
        return Ok(TicketTyped::Id(text.to_uppercase()));
    }
    if let Some(m) = NUMBER.captures(&text) {
        let number = &m[1];
        let Some(team) = branch_ticket
            .and_then(|t| t.split_once('-'))
            .map(|(k, _)| k)
        else {
            return Err(format!(
                "Ticket {number} needs a team key, and this tab's branch doesn't name one. Type it in full, like ABC-{number}."
            ));
        };
        return Ok(TicketTyped::Id(format!("{}-{number}", team.to_uppercase())));
    }
    Err(format!("Not a ticket ID, number or Linear URL: {text}"))
}

/// The tab number typed in Go to a tab by number's box (tab-goto.sh took digits alone).
pub fn tab_number(text: &str) -> Option<usize> {
    let text = text.trim();
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    text.parse().ok().filter(|n| *n > 0)
}

/// The line the clipboard holds, when it is what a field asks for, to start
/// the field with, as pr-open.zsh and ticket-open.zsh did with pbpaste.
pub fn prefill(clipboard: Option<&str>, takes: impl Fn(&str) -> bool) -> String {
    let line: String = clipboard
        .and_then(|c| c.lines().next())
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    if !line.is_empty() && takes(&line) {
        line
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_view_has_a_command_and_four_have_keys() {
        let manifest = manifest();
        for view in ViewId::BUILT_IN {
            let name = format!("mission-{}", view.slug());
            assert_eq!(view_named(&name), Some(*view), "{name}");
        }
        assert_eq!(
            view_named("mission-plugin:deploys"),
            Some(ViewId::plugin("deploys"))
        );
        assert_eq!(ViewId::WORK_MAP.slug(), "work-map");
        assert!(ViewId::PRS.tags().contains(&"github"));
        assert!(ViewId::INBOX.tags().contains(&"linear"));
        let keyed: Vec<_> = manifest
            .palette
            .iter()
            .filter_map(|c| c.key.as_deref())
            .collect();
        assert_eq!(keyed, ["C-w", "M-O", "M-/", "M-R"]);
        let pane_nav = manifest
            .palette
            .iter()
            .find(|c| c.name == PANE_NAV)
            .unwrap();
        assert_eq!(pane_nav.listed, When::Never);
    }

    #[test]
    fn vim_is_known_by_its_program() {
        for vim in [
            "vim",
            "nvim",
            "vi",
            "view",
            "gvim",
            "vimdiff",
            "nvimdiff",
            "/usr/bin/nvim",
        ] {
            assert!(is_vim(vim), "{vim}");
        }
        for other in ["zsh", "claude", "node", "vimx-thing", "less", "nview2"] {
            assert!(!is_vim(other), "{other}");
        }
    }

    #[test]
    fn the_diff_and_notes_take_the_pane_keys() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(takes_pane_keys(&args(&[
            "/home/u/.local/bin/switchboard",
            "diff",
            "/r"
        ])));
        assert!(takes_pane_keys(&args(&["switchboard", "notes"])));
        // Notes' placeholder in its own tab, the views, a shell, and Vim
        // (which takes C-w alone) don't.
        for other in [
            &["switchboard", "notes", "away"][..],
            &["switchboard", "pr-view"],
            &["zsh"],
            &["diff", "a", "b"],
            &["nvim", "x"],
        ] {
            assert!(!takes_pane_keys(&args(other)), "{other:?}");
        }
    }

    #[test]
    fn a_pr_is_a_link_or_a_number() {
        assert_eq!(pr_typed(" #12345 "), Some(PrTyped::Number(12345)));
        assert_eq!(
            pr_typed("https://github.com/o/r/pull/12/files"),
            Some(PrTyped::Url {
                url: "https://github.com/o/r/pull/12/files".into(),
                number: 12
            })
        );
        assert_eq!(pr_typed("https://github.com/o/r/issues/12"), None);
        assert_eq!(pr_typed("twelve"), None);
    }

    #[test]
    fn a_ticket_is_a_link_an_id_or_a_number_in_the_branchs_team() {
        assert_eq!(
            ticket_typed("abc-12", None),
            Ok(TicketTyped::Id("ABC-12".into()))
        );
        assert_eq!(
            ticket_typed("#34", Some("ENG-1")),
            Ok(TicketTyped::Id("ENG-34".into()))
        );
        assert!(
            ticket_typed("34", None)
                .unwrap_err()
                .contains("like ABC-34")
        );
        assert_eq!(
            ticket_typed("https://linear.app/team/issue/abc-9/a-title", None),
            Ok(TicketTyped::Url {
                url: "https://linear.app/team/issue/abc-9/a-title".into(),
                id: "ABC-9".into()
            })
        );
        assert!(ticket_typed("what", None).unwrap_err().starts_with("Not a"));
    }

    #[test]
    fn tab_numbers_are_digits_alone() {
        assert_eq!(tab_number(" 12 "), Some(12));
        assert_eq!(tab_number("0"), None);
        assert_eq!(tab_number("1a"), None);
        assert_eq!(tab_number(""), None);
    }

    #[test]
    fn the_clipboard_fills_a_field_only_with_what_it_takes() {
        let pr = |t: &str| pr_typed(t).is_some();
        assert_eq!(prefill(Some("#12\nmore"), pr), "#12");
        assert_eq!(prefill(Some("some words"), pr), "");
        assert_eq!(prefill(None, pr), "");
    }
}

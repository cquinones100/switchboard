//! The browser view on the server: its palette commands (open a page, the
//! tab's artifacts or its newest one, signing in), `browse-open` for `switchboard browse`, and
//! the view's pane opened beside the tab's, as the behavior map's is. The
//! view's pane is marked `@browse_view`, and the page it shows is the tab's
//! `@tab_browse`, set here before the view starts, which the view reads.
//!
//! Every tab may have a browser view, each a page of the one Chrome they
//! share (`super::cdp`), so they share its cookies, each in a window of its
//! own. Chrome lets one Chrome at a time use a profile, so
//! signing in closes every view, and Chrome with the last, before the
//! visible window opens on the profile.
//! Everything that reads a file or starts Chrome runs off the server's
//! task.

use crate::mux::part::{Ctx, CtxExt, Part};
use crate::mux::server::{ClientId, Reply, Server};
use crate::mux::{PaneId, TabId};
use crate::settings::{self, Key};
use crate::ui::{PickItem, Picker};
use switchboard_plugin_api::Manifest;

/// The option marking the view's pane.
pub const BROWSE_VIEW: &str = "@browse_view";

/// The palette's commands.
pub const OPEN: &str = "browse-open";
pub const NEW: &str = "browse-new";
pub const ARTIFACTS: &str = "browse-artifacts";
pub const NEWEST_ARTIFACT: &str = "browse-newest-artifact";
pub const SIGN_IN: &str = "browse-sign-in";

/// Where signing in starts unless you type another site.
const CLAUDE: &str = "https://claude.ai";

/// How the view is opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Opening {
    /// From M-p: in the pane's place where the side panel has no room, and
    /// given the keys.
    ByYou,
    /// From `switchboard browse`: in the side panel alone, the keys left
    /// where they were.
    Beside,
}

/// The browser view's part, which keeps nothing of its own.
pub struct Browser;

impl Part for Browser {
    fn name(&self) -> &'static str {
        "the browser view"
    }

    fn stateless() -> Option<Self> {
        Some(Browser)
    }

    fn manifest() -> Manifest {
        Manifest::new("browser", "")
            .palette(
                NEW,
                "Open a browser in the side panel",
                "The browser view beside the pane on a blank page, its address bar ready for an address or words to search for (Settings' browser_search); with a browser view already in the tab, the keys go to it (Settings' browser_view).",
                &["browser", "web", "new", "blank"],
                None,
            )
            .palette(
                OPEN,
                "Open a page in the side panel",
                "Asks for an address (https://, or http://localhost) and shows the page beside the pane in the browser view, a headless Chrome in a profile of Switchboard's own (in the macOS app, a page of macOS's own web engine), clickable, scrolled with the wheel and typed into while it has the keys; M-Esc closes it, M-g gives the keys back (Settings' browser_view).",
                &["browser", "web", "page", "url"],
                None,
            )
            .palette(
                ARTIFACTS,
                "Show this tab's artifacts",
                "The claude.ai artifacts the tab's Claude linked to or published, newest first and chosen, with their titles; the one chosen opens in the browser view beside the pane, and a tab with one opens it with no list (Settings' browser_view; sign in to claude.ai once with \"Sign in to a site for the browser view\", or in the macOS app on the page itself).",
                &["browser", "artifact", "claude"],
                Some("M-k"),
            )
            .palette(
                NEWEST_ARTIFACT,
                "Open the tab's newest artifact",
                "The newest claude.ai artifact the tab's Claude linked to or published, opened in the browser view beside the pane with no list to pick from, or shown in the tab's browser view when one is open; \"Show this tab's artifacts\" (M-k) lists them all (Settings' browser_view).",
                &["browser", "artifact", "claude", "newest"],
                None,
            )
            .palette(
                SIGN_IN,
                "Sign in to a site for the browser view",
                "Opens the browser view's own Chrome profile in a visible window at a site you pick (claude.ai first), so you sign in once and the view is signed in after; closes any browser view open, since Chrome lets one window at a time use a profile; in the macOS app, sign in on the page itself (Settings' browser_view).",
                &["browser", "login", "claude", "profile"],
                None,
            )
    }

    fn run(&mut self, ctx: &mut dyn Ctx, client: ClientId, name: &str, _pane: Option<PaneId>) {
        if !settings::is_on(Key::BROWSER_VIEW) {
            ctx.say(Some(client), super::OFF);
            return;
        }
        match name {
            NEW => new_browser(ctx, client),
            OPEN => ask_address(ctx, client),
            ARTIFACTS => artifacts(ctx, client, Choose::FromList),
            NEWEST_ARTIFACT => artifacts(ctx, client, Choose::Newest),
            SIGN_IN => sign_in(ctx, client),
            _ => {}
        }
    }
}

/// Whether a pane is a browser view.
pub fn is_view(ctx: &dyn Ctx, pane: PaneId) -> bool {
    ctx.panes()
        .get(&pane)
        .is_some_and(|s| s.opts.get(BROWSE_VIEW).is_some_and(|v| v == "1"))
}

/// The browser view open in a tab.
pub fn open_in(ctx: &dyn Ctx, tab: TabId) -> Option<PaneId> {
    ctx.tab(tab)?
        .layout
        .panes()
        .into_iter()
        .find(|p| is_view(ctx, *p))
}

/// Every browser view open, in any tab.
fn every_view(ctx: &dyn Ctx) -> Vec<PaneId> {
    let mut views: Vec<PaneId> = ctx
        .panes()
        .keys()
        .copied()
        .filter(|p| is_view(ctx, *p))
        .collect();
    views.sort_unstable();
    views
}

/// `switchboard look` showing `pictures` beside a tab's pane (not over
/// it): the newest of the pictures and the browser view takes the side
/// panel, so a page shown there closes for them.
pub fn room_for_pictures(ctx: &mut dyn Ctx, tab: Option<TabId>, pictures: usize, beside: bool) {
    if (1..=crate::ui::pictures::MOST).contains(&pictures)
        && beside
        && let Some(view) = tab.and_then(|t| open_in(ctx, t))
    {
        crate::views::Views::close_view(ctx, view);
    }
}

/// M-g with a browser view's pane in front: the keys back to the tab's
/// pane beside it. Whether it was one.
pub fn give_keys_back(ctx: &mut dyn Ctx, client: ClientId) -> bool {
    let Some(pane) = ctx.current_pane(client).filter(|p| is_view(ctx, *p)) else {
        return false;
    };
    let Some(tab) = ctx.pane_tab(pane) else {
        return false;
    };
    let work = Some(crate::views::Views::work_pane(ctx, tab, pane))
        .filter(|w| *w != pane)
        .or_else(|| {
            let panes = ctx.tab(tab)?.layout.panes();
            panes.into_iter().find(|p| *p != pane)
        });
    if let Some(work) = work {
        ctx.focus_pane(work);
    }
    true
}

/// The client's pane and its tab.
fn here(ctx: &dyn Ctx, client: ClientId) -> Option<(PaneId, TabId)> {
    let pane = ctx.current_pane(client)?;
    Some((pane, ctx.pane_tab(pane)?))
}

/// M-p's "Open a browser in the side panel": the view on a blank page, its
/// address bar edited, or the keys to the tab's view when one is open.
fn new_browser(ctx: &mut dyn Ctx, client: ClientId) {
    let Some((pane, tab)) = here(ctx, client) else {
        return;
    };
    if let Some(view) = open_in(ctx, tab) {
        ctx.uncover(client, view);
        ctx.focus_pane(view);
        return;
    }
    if let Err(e) = open(ctx, Some(client), tab, pane, super::BLANK, Opening::ByYou) {
        ctx.say(Some(client), &e);
    }
}

/// M-p's "Open a page in the side panel": an address asked for, the tab's
/// page offered first.
fn ask_address(ctx: &mut dyn Ctx, client: ClientId) {
    let Some((pane, tab)) = here(ctx, client) else {
        return;
    };
    let items: Vec<PickItem> = ctx
        .tab_opt(tab, super::TAB_BROWSE)
        .into_iter()
        .map(|u| PickItem::new(u.clone(), u))
        .collect();
    let picker = Picker::new("Open a page in the side panel", items)
        .prompt("https://… or http://localhost…")
        .free();
    ctx.pick(client, picker, move |ctx, client, picked| {
        let Some(picked) = picked else {
            return;
        };
        let opened = super::check_address(&picked.value)
            .and_then(|url| open(ctx, Some(client), tab, pane, &url, Opening::ByYou));
        if let Err(e) = opened {
            ctx.say(Some(client), &e);
        }
    });
}

/// Which of the tab's artifacts opens.
#[derive(Clone, Copy)]
enum Choose {
    /// M-k's "Show this tab's artifacts": the one picked from them all,
    /// or the only one.
    FromList,
    /// "Open the tab's newest artifact": the newest, with no list.
    Newest,
}

/// The tab's artifacts, newest first, or what to say instead.
fn found_or_say(
    found: Result<Vec<crate::agent::transcript::Artifact>, String>,
) -> Result<Vec<crate::agent::transcript::Artifact>, String> {
    match found {
        Ok(found) if found.is_empty() => {
            Err("The tab's Claude hasn't linked to or published a claude.ai artifact".into())
        }
        other => other,
    }
}

/// An artifact's address opened in the tab's browser view beside `pane`.
fn open_artifact(ctx: &mut dyn Ctx, client: ClientId, tab: TabId, pane: PaneId, url: &str) {
    let opened = super::check_address(url)
        .and_then(|url| open(ctx, Some(client), tab, pane, &url, Opening::ByYou));
    if let Err(e) = opened {
        ctx.say(Some(client), &e);
    }
}

/// M-p's "Show this tab's artifacts" and M-k's "Open the tab's newest
/// artifact": the transcript read off the server's task, then the links
/// listed newest first, or the newest opened.
fn artifacts(ctx: &mut dyn Ctx, client: ClientId, choose: Choose) {
    let Some((pane, tab)) = here(ctx, client) else {
        return;
    };
    let Some((_, file)) = crate::views::Views::transcript_in(ctx, tab) else {
        ctx.say(
            Some(client),
            "This tab has no Claude conversation to find artifacts in",
        );
        return;
    };
    ctx.off_task(
        client,
        move || {
            // A session that hasn't written its first turn has no file yet,
            // and so no artifact.
            match std::fs::read_to_string(&file) {
                Ok(text) => Ok(crate::agent::transcript::artifacts(&text)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
                Err(e) => Err(format!("Couldn't read the tab's conversation: {e}")),
            }
        },
        move |ctx, client, found| match (found_or_say(found), choose) {
            (Err(e), _) => ctx.say(Some(client), &e),
            (Ok(found), Choose::Newest) => open_artifact(ctx, client, tab, pane, &found[0].url),
            (Ok(found), Choose::FromList) if found.len() == 1 => {
                open_artifact(ctx, client, tab, pane, &found[0].url)
            }
            (Ok(found), Choose::FromList) => {
                let items = found
                    .into_iter()
                    .map(|a| {
                        let text = match &a.title {
                            Some(t) => format!("{t}  {}", a.url),
                            None => a.url.clone(),
                        };
                        PickItem::new(text, a.url)
                    })
                    .collect();
                let picker = Picker::new("This tab's artifacts", items).keep_order();
                ctx.pick(client, picker, move |ctx, client, picked| {
                    if let Some(picked) = picked {
                        open_artifact(ctx, client, tab, pane, &picked.value);
                    }
                });
            }
        },
    );
}

/// M-p's "Sign in to a site for the browser view": the profile opened in
/// a visible window at the site picked, once every view is closed and their
/// Chrome has quit, which is asked first while either is open, since Chrome
/// opens a profile in one Chrome at a time.
fn sign_in(ctx: &mut dyn Ctx, client: ClientId) {
    let is_native = |c: &crate::mux::server::Client| c.native.is_some();
    if ctx.clients().get(&client).is_some_and(is_native) {
        return ctx.say(
            Some(client),
            "Sign in on the page itself: the macOS app's pages keep their own sign-ins, apart from the browser view's Chrome",
        );
    }
    let picker = Picker::new(
        "Sign in to a site for the browser view",
        vec![PickItem::new(CLAUDE, CLAUDE)],
    )
    .prompt("https://…")
    .free();
    ctx.pick(client, picker, move |ctx, client, picked| {
        let Some(picked) = picked else {
            return;
        };
        let url = match super::check_address(&picked.value) {
            Ok(u) => u,
            Err(e) => return ctx.say(Some(client), &e),
        };
        // With no view open, a Chrome of theirs still running has nothing
        // left to lose, and is asked to quit without a question.
        let views = every_view(ctx);
        if views.is_empty() {
            return open_sign_in(ctx, client, url);
        }
        let question = match views.len() {
            1 => "Close the open browser view and quit its Chrome to sign in?".to_string(),
            n => format!("Close the {n} open browser views and quit their Chrome to sign in?"),
        };
        ctx.ask(
            client,
            crate::ui::Confirm::new(question),
            move |ctx, client, yes| {
                if !yes {
                    return;
                }
                for view in every_view(ctx) {
                    crate::views::Views::close_view(ctx, view);
                }
                open_sign_in(ctx, client, url);
            },
        );
    });
}

/// The sign-in window opened on `url`, off the server's task, since it
/// waits for the views' Chrome to let go of the profile.
fn open_sign_in(ctx: &mut dyn Ctx, client: ClientId, url: String) {
    ctx.off_task(
            client,
            move || {
                let chrome = super::cdp::find_chrome().ok_or(super::cdp::NEEDS_CHROME)?;
                super::cdp::sign_in(&chrome, &super::profile_dir(), &url)
            },
            |ctx, client, done: Result<(), String>| match done {
                Ok(()) => ctx.say(
                    Some(client),
                    "Chrome is opening the sign-in window: sign in there, then quit that Chrome (⌘Q, not only its window): the browser view uses its profile once it has quit",
                ),
                Err(e) => ctx.say(Some(client), &e),
            },
        );
}

/// The view on `url` beside `pane`, giving its pane; else what to say.
pub fn open(
    ctx: &mut dyn Ctx,
    client: Option<ClientId>,
    tab: TabId,
    pane: PaneId,
    url: &str,
    opening: Opening,
) -> Result<PaneId, String> {
    if !settings::is_on(Key::BROWSER_VIEW) {
        return Err(super::OFF.into());
    }
    let pane = crate::views::Views::work_pane(ctx, tab, pane);
    let command = vec![crate::views::exe(), "browse-view".into()];
    let mark = |ctx: &mut dyn Ctx, view: PaneId| {
        if let Some(slot) = ctx.pane_mut(view) {
            slot.opts.insert(BROWSE_VIEW.into(), "1".into());
        }
    };
    // The side panel alone: the view already in the tab, an empty side
    // panel, or, asked by you, the views there, which it replaces. Checked
    // before another tab's view closes, so a refusal closes nothing.
    let existing = open_in(ctx, tab);
    let room = existing.is_some()
        || ctx.side_panel_spare(tab)
        || (opening == Opening::ByYou && ctx.beside(tab).is_some());
    if !room {
        return Err(match opening {
            Opening::ByYou => "No room beside the pane for the browser view, which opens in the side panel beside a narrow lone pane: close the split or narrow the pane".into(),
            Opening::Beside => "No empty room beside the pane for the browser view, which leaves a view there open: M-p's \"Open a page in the side panel\" replaces it".into(),
        });
    }
    let before = ctx
        .tab(tab)
        .and_then(|t| t.opts.get(super::TAB_BROWSE).cloned());
    ctx.set_tab_opt(tab, super::TAB_BROWSE, Some(url));
    let failed = |ctx: &mut dyn Ctx, e: anyhow::Error| {
        ctx.set_tab_opt(tab, super::TAB_BROWSE, before.as_deref());
        format!("Couldn't open the browser view: {e:#}")
    };
    if let Some(old) = existing {
        ctx.replace_program(old, Some(command))
            .map_err(|e| failed(ctx, e))?;
        mark(ctx, old);
        // Loaded again, as the view started again loads it.
        for c in ctx.clients_mut().values_mut() {
            crate::mux::native::tell_page_again(c, tab);
        }
        if opening == Opening::ByYou {
            if let Some(client) = client {
                ctx.uncover(client, old);
            }
            ctx.focus_pane(old);
        }
        return Ok(old);
    }
    let taken = match opening {
        Opening::ByYou => ctx.take_side_panel(tab, "browse-view", command.clone(), client),
        Opening::Beside => None,
    };
    let view = match taken {
        Some(opened) => opened,
        None => ctx.open_in_place(pane, "browse-view", command, client),
    }
    .map_err(|e| failed(ctx, e))?;
    mark(ctx, view);
    if opening == Opening::Beside {
        ctx.focus_pane(pane);
    }
    Ok(view)
}

impl Server {
    /// Whether the tab header's `M-k Artifact` is lit, a browser view open
    /// in the tab; `None` with the browser view off, which hides the key.
    pub fn tab_artifact(&self, tab: TabId) -> Option<bool> {
        settings::is_on(Key::BROWSER_VIEW).then(|| open_in(self, tab).is_some())
    }

    /// `browse-open <url>`: the page beside the caller's pane, the keys left
    /// with it (`switchboard browse`).
    pub(crate) fn cmd_browse(&mut self, args: &[String], caller: Option<PaneId>) -> Reply {
        if !settings::is_on(Key::BROWSER_VIEW) {
            return Reply::fail(super::OFF);
        }
        let [url] = args else {
            return Reply::fail("usage: browse-open <url>");
        };
        let url = match super::check_address(url) {
            Ok(u) => u,
            Err(e) => return Reply::fail(format!("browse-open: {e}")),
        };
        let Some(pane) = caller else {
            return Reply::fail("browse-open: run it in a pane, beside which it opens");
        };
        let Some(tab) = self.pane_tab(pane) else {
            return Reply::fail("browse-open: the pane is in no tab");
        };
        let client = self.press_client(Some(pane));
        self.opening_beside = true;
        let opened = self.with(|_: &mut crate::views::Views, ctx| {
            open(ctx, client, tab, pane, &url, Opening::Beside)
        });
        self.opening_beside = false;
        if opened.is_ok() {
            self.beside_done(tab);
        }
        match opened {
            Ok(_) => Reply::ok(""),
            Err(e) => Reply::fail(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_palette_lists_the_five_commands_the_artifacts_on_m_k() {
        let names: Vec<String> = Browser::manifest()
            .palette
            .into_iter()
            .map(|c| c.name)
            .collect();
        assert_eq!(names, [NEW, OPEN, ARTIFACTS, NEWEST_ARTIFACT, SIGN_IN]);
        let list = Browser::manifest()
            .palette
            .into_iter()
            .find(|c| c.name == ARTIFACTS)
            .unwrap();
        assert_eq!(list.about, "Show this tab's artifacts");
        assert_eq!(list.key.as_deref(), Some("M-k"));
    }

    #[test]
    fn m_k_opens_the_newest_artifact_and_says_so_with_none() {
        let text = [
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"[Old](https://claude.ai/artifact/old1)"}]}}"#,
            r#"{"type":"assistant","message":{"content":[{"type":"text","text":"[New](https://claude.ai/artifact/new2)"}]}}"#,
        ]
        .join("\n");
        let found = found_or_say(Ok(crate::agent::transcript::artifacts(&text))).unwrap();
        assert_eq!(found[0].url, "https://claude.ai/artifact/new2");
        let none = found_or_say(Ok(crate::agent::transcript::artifacts(""))).unwrap_err();
        assert!(none.contains("hasn't linked to or published"), "{none}");
    }
}

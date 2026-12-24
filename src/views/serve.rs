//! The server's side of the views: what M-v, M-i, M-r, M-l and M-S-f do,
//! and the palette's link commands, as tmux.conf bound them to pr-view.sh,
//! ticket-view.sh, gh-open.sh, linear-ticket.sh, search.sh and
//! link-view.sh, and the PR view's menu's failing checks and
//! /resolve-conflicts, which pr-ready.sh offered (M-m's box, until the PR
//! view took it in).
//!
//! The link commands list what the pane shows (`shown`): read a link
//! beside it, open one in the browser, copy one, or open an image or video
//! in its app, each list's Ctrl-O doing the other thing link-view.sh's
//! `pick` and `media` offered. In the notes pane, the links are the note's,
//! since Notes shows a link's text alone.
//! Each list holds the newest first, across the pane, what you sent its
//! Claude and the note (`seen`).
//!
//! A view opens in a pane split off to the right of the pane you are in
//! (`open_beside`), running one of Switchboard's own programs, and is
//! marked with a pane option (`@pr_view`, `@ticket_view`, `@link_view`
//! with the link in `@link_url`, `@checks_view`), so the key that opened it
//! finds it in the tab and closes it, and the link view gives way to the
//! next link read. Anything that waits on GitHub, Linear or Claude runs off
//! the server's task and reports back with a `ViewsEvent`; what can't be
//! done is said in a box (`say`), as gh-open.sh's box said why, since a key
//! that does nothing reads as broken. A key of a service turned off in
//! Settings shows its tip (`github_off`, `linear_off`) the first time, as
//! settings.sh's binding did, and nothing after (`Server::act` checks
//! every action's tags first).

use crate::settings::Key;
use std::path::PathBuf;

use serde_json::Value;

use super::commands;
use super::search::{self, Found, Source};
use super::search_box::SearchBox;
use super::shown::{self, Shown};
use super::{ViewsEvent, page, seen};
use crate::integrations::{github, linear};
use crate::items::Item;
use crate::mux::part::{Answers, Ctx, CtxExt, Part};
use crate::mux::server::{ClientId, Event};
use crate::mux::{Direction, PaneId, TabId};
use crate::net::{self, ErrorKind};
use crate::tabs::TabNames;
use crate::tickets::{self, Kept, Ticket};
use crate::ui::{Outcome, PickItem, Picker};
use crate::views::Views;
use crate::{links, paths, settings, util};

/// The options marking the panes the views open.
pub const PR_VIEW: &str = "@pr_view";
pub const TICKET_VIEW: &str = "@ticket_view";
/// The ticket a ticket view's pane shows (M-i's, or a link view reading a
/// Linear link), for telling it when the lookups see the ticket change
/// (`Server::views_follow`).
pub const TICKET_ID: &str = "@ticket_view_id";
/// The tab option holding the ticket or project chosen for it
/// (`Ticket::arg`), which comes before any found from its branch or name.
pub const TAB_TICKET: &str = "@tab_ticket";
/// The picker's row that lets a chosen ticket go.
const AUTOMATIC: &str = "automatic";
pub const LINK_VIEW: &str = "@link_view";
pub const LINK_URL: &str = "@link_url";
pub const CHECKS_VIEW: &str = "@checks_view";
/// A view that follows what it shows (`follow`), which M-p's "Read this
/// view again" asks on its socket (src/views/again.rs): set as the server
/// opens one, and gone with its program (`respawn::PROGRAM_MARKS`).
pub const VIEW_FOLLOWS: &str = "@view_follows";

/// The share of the pane a view takes, as tmux.conf's `split-window -l`.
/// The longest a link's opening message stays up, closed before then when
/// the open answers.
const OPENING_UP_TO: u64 = 120;
const VIEW_PERCENT: u16 = 45;
const LINK_PERCENT: u16 = 50;

/// The program to run in a view's pane: this binary.
pub(crate) fn exe() -> String {
    crate::util::exe()
        .ok()
        .filter(|p| p.exists())
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "switchboard".into())
}

fn is_readable(url: &str) -> bool {
    shown::safe(url) && (url.starts_with("file://") || links::host_of(url).is_some())
}

/// How a list marks a link that comes from the note open in the tab, as
/// it marks one you gave Claude (`given::LABEL`).
const IN_THE_NOTE: &str = "in the note";

/// What the media list shows beside a file only the conversation named.
const CONVERSATION: &str = "from the conversation";

/// The mission control view in front of a client, as the link, tab and
/// media commands read it (`Views::in_front`).
pub(super) struct InFront {
    pub title: String,
    pub slack: bool,
    pub texts: Vec<crate::mission::view_text::Text>,
    /// Its rows, the chosen one first, then newest first.
    pub rows: Vec<Item>,
}

/// The rows of a list of what a pane shows, each giving its address.
fn rows(found: &[Shown]) -> Vec<PickItem> {
    found
        .iter()
        .map(|f| PickItem::new(f.row(), f.url.clone()))
        .collect()
}

impl Part for Views {
    fn manifest() -> switchboard_plugin_api::Manifest {
        super::manifest()
    }

    fn run(&mut self, ctx: &mut dyn Ctx, client: ClientId, name: &str, _pane: Option<PaneId>) {
        self.command(ctx, client, name);
    }

    fn name(&self) -> &'static str {
        "the PR, ticket and link views"
    }

    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        self.maps.tick(ctx);
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<ViewsEvent>() {
            self.event(ctx, *event);
        }
    }
}

impl Views {
    /// A view's command, from its key or the palette.
    pub fn command(&mut self, ctx: &mut dyn Ctx, client: ClientId, name: &str) {
        if let Some(service) =
            crate::integrations::tagged_off(&crate::mux::keys::Action::part(name).tags())
        {
            self.service_off(ctx, client, service);
            return;
        }
        match name {
            commands::PR_VIEW => self.toggle_pr_view(ctx, client),
            commands::TICKET_VIEW => self.toggle_ticket_view(ctx, client),
            commands::OPEN_PR => self.open_on_github(ctx, client, false, false),
            commands::OPEN_REPO => self.open_on_github(ctx, client, true, false),
            commands::OPEN_TICKET => self.open_ticket(ctx, client, false),
            commands::OPEN_PR_BESIDE => self.open_on_github(ctx, client, false, true),
            commands::OPEN_REPO_BESIDE => self.open_on_github(ctx, client, true, true),
            commands::OPEN_TICKET_BESIDE => self.open_ticket(ctx, client, true),
            commands::OPEN_LINK_BESIDE => self.pick_link_beside(ctx, client),
            commands::CHOOSE_TICKET => {
                if let Some(tab) = Self::here(ctx, client).map(|(_, tab, _)| tab) {
                    self.choose_ticket(ctx, client, tab, false);
                }
            }
            commands::FAILING_CHECKS => self.failing_checks(ctx, client),
            commands::RESOLVE_CONFLICTS => {
                if let Some(tab) = Self::here(ctx, client).map(|(_, tab, _)| tab) {
                    self.resolve_in_tab(ctx, client, tab);
                }
            }
            commands::SEARCH_EVERYTHING => self.search_everything(ctx, client, ""),
            commands::SEARCH_TABS => self.search_everything(ctx, client, Source::Tabs.prefix()),
            commands::SEARCH_NOTES => self.search_everything(ctx, client, Source::Notes.prefix()),
            commands::SEARCH_LINEAR => self.search_everything(ctx, client, Source::Linear.prefix()),
            commands::SEARCH_GITHUB => self.search_everything(ctx, client, Source::GitHub.prefix()),
            commands::SEARCH_SLACK => self.search_everything(ctx, client, Source::Slack.prefix()),
            commands::READ_LINK => self.ask_link(ctx, client),
            commands::OPEN_LINK_BEING_READ => self.open_link_read(ctx, client),
            commands::OPEN_SLACK_MESSAGE => self.open_slack_message(ctx, client),
            commands::OPEN_LINK => self.pick_link(ctx, client, false),
            commands::COPY_LINK => self.pick_link(ctx, client, true),
            commands::GO_TO_MENTIONED_TAB => self.pick_mentioned_tab(ctx, client, false),
            commands::COPY_MENTIONED_TAB => self.pick_mentioned_tab(ctx, client, true),
            commands::OPEN_MEDIA => self.open_media(ctx, client),
            commands::OPEN_CODE => ctx.open_code(client),
            commands::BEHAVIOR_MAP => crate::behavior_map::serve::by_you(ctx, client, false),
            commands::BEHAVIOR_MAP_TOGGLE => crate::behavior_map::serve::by_you(ctx, client, true),
            commands::OPEN_MERGE_QUEUE => self.open_merge_queue(ctx, client),
            commands::OPEN_LINEAR_PROJECT => self.open_project(ctx, client),
            commands::COPY_TICKET_ID => self.copy_ticket(ctx, client, false),
            commands::COPY_TICKET_URL => self.copy_ticket(ctx, client, true),
            commands::COPY_PR_NUMBER => self.copy_pr(ctx, client, false),
            commands::COPY_PR_URL => self.copy_pr(ctx, client, true),
            commands::CLEAR_IMAGE_CACHE => self.clear_image_cache(ctx, client),
            commands::REFRESH_VIEW => self.read_again(ctx, client),
            name => self.run_in_front(ctx, client, name),
        }
    }

    /// What the views' work off the task found.
    pub fn event(&mut self, ctx: &mut dyn Ctx, event: ViewsEvent) {
        match event {
            ViewsEvent::Say { client, text } => ctx.say(Some(client), &text),
            ViewsEvent::Maps(has) => self.maps.answer(ctx, has),
            ViewsEvent::Open {
                client,
                url,
                beside,
            } => self.open_link_where(ctx, client, url, beside),
            ViewsEvent::Opening { client, words } => {
                // Never on another client, where nothing would close it.
                if !ctx.clients().contains_key(&client) {
                    return;
                }
                // Up until the open answers (`Opened`), however long handing
                // the link over takes.
                ctx.say_for(Some(client), &words, OPENING_UP_TO);
            }
            ViewsEvent::Opened {
                client,
                words,
                shown,
            } => self.link_opened(ctx, client, &words, shown),
            ViewsEvent::Copy { client, text } => self.copy_said(ctx, client, &text),
            ViewsEvent::Ask {
                client,
                search,
                query,
                sources,
                pane,
            } => self.search_ask(ctx, client, search, query, sources, pane),
            ViewsEvent::Chips { off } => {
                if let Err(e) = search::write_off(&off) {
                    ctx.say(None, &format!("Couldn't keep the search's sources: {e:#}"));
                }
            }
            ViewsEvent::Found {
                client,
                search,
                source,
                rows,
            } => self.search_found(ctx, client, search, source, rows),
        }
    }

    /// A key of a service turned off in Settings: its tip the first time,
    /// and nothing after, as the bindings settings.sh gave such keys did.
    pub(crate) fn service_off(&mut self, ctx: &mut dyn Ctx, client: ClientId, service: &str) {
        ctx.tip(&format!("{service}_off"), Some(client));
    }

    /// The pane a key acts on, its tab, and its directory.
    pub(crate) fn here(ctx: &dyn Ctx, client: ClientId) -> Option<(PaneId, TabId, PathBuf)> {
        let pane = ctx.current_pane(client)?;
        let slot = ctx.pane(pane)?;
        let dir = ctx.pane_dir(pane).unwrap_or_else(paths::home);
        Some((pane, slot.tab, dir))
    }

    /// The directory a view key reads: the narrow lone pane's with views
    /// beside it (`beside`), whichever pane has the focus, else `work_dir`.
    pub(crate) fn side_dir(ctx: &dyn Ctx, tab: TabId, pane: PaneId) -> PathBuf {
        ctx.view_dir(tab, pane).resolve()
    }

    /// The directory a tab's work is in, for its ticket: the focused
    /// pane's, unless that pane is Notes beside the work, which runs
    /// in your home; then another pane's of the tab.
    pub(crate) fn work_dir(ctx: &dyn Ctx, tab: TabId, pane: PaneId) -> PathBuf {
        ctx.view_dir(tab, pane).work()
    }

    /// The pane a view about the tab's work opens beside: the narrow lone
    /// pane with views beside it (`beside`), else `pane`, unless it is
    /// Notes beside the work, then the tab's first other pane.
    pub(crate) fn work_pane(ctx: &dyn Ctx, tab: TabId, pane: PaneId) -> PaneId {
        if let Some(b) = ctx.beside(tab) {
            return b.lone;
        }
        let notes = |p: &PaneId| {
            ctx.panes()
                .get(p)
                .is_some_and(|s| s.opts.contains_key("@notes_pane"))
        };
        if !notes(&pane) {
            return pane;
        }
        ctx.tab(tab)
            .and_then(|t| t.layout.panes().into_iter().find(|p| !notes(p)))
            .unwrap_or(pane)
    }

    /// Closes a view (the ticket's, the behavior map) as M-w closes a pane: a shell in its place when
    /// it is the tab's last, and, in place of a pane no longer there,
    /// standing in for nothing, a shell rather than no tab.
    pub(crate) fn close_view(ctx: &mut dyn Ctx, view: PaneId) {
        if ctx.parked_of(view).is_none()
            && let Some(slot) = ctx.pane_mut(view)
        {
            slot.opts.remove(crate::diff::in_place::IN_PLACE);
        }
        ctx.close_only_pane(view, true);
    }

    /// A ticket view read again in its own place, on `ticket`, or a shell
    /// with none: its program replaced, the tab not handed to other work.
    fn read_view_again(&mut self, ctx: &mut dyn Ctx, view: PaneId, ticket: Option<Ticket>) {
        let arg = ticket.as_ref().map(Ticket::arg);
        let command = arg
            .clone()
            .map(|arg| vec![exe(), "ticket-view".into(), "--ticket".into(), arg]);
        if ctx.replace_program(view, command).is_ok()
            && let Some(arg) = arg
            && let Some(slot) = ctx.pane_mut(view)
        {
            slot.opts.insert(TICKET_ID.into(), arg);
            slot.opts.insert(TICKET_VIEW.into(), "1".into());
            slot.opts.insert(VIEW_FOLLOWS.into(), "1".into());
        }
    }

    /// Every ticket view in a tab's layout, on screen.
    pub(crate) fn ticket_views_shown(ctx: &dyn Ctx, tab: TabId) -> Vec<PaneId> {
        let Some(t) = ctx.tab(tab) else {
            return Vec::new();
        };
        t.layout
            .panes()
            .into_iter()
            .filter(|p| {
                ctx.panes()
                    .get(p)
                    .is_some_and(|s| s.opts.get(TICKET_VIEW).is_some_and(|v| v == "1"))
            })
            .collect()
    }

    /// The pane in a tab marked with `mark`.
    pub fn marked_in(&self, ctx: &dyn Ctx, tab: TabId, mark: &str) -> Option<PaneId> {
        ctx.tab(tab)?.layout.panes().into_iter().find(|p| {
            ctx.panes()
                .get(p)
                .is_some_and(|s| s.opts.get(mark).is_some_and(|v| v == "1"))
        })
    }

    /// Runs `switchboard <args>` in a pane to the right of `pane`, taking
    /// `percent` of its width, focused and marked with `mark`, as the views'
    /// `split-window -h` did, the PR and the ticket in its place instead.
    /// Beside a narrow lone pane with views beside it, whichever pane
    /// `pane` is, it takes their place (`take_side_panel`), as M-v does.
    /// Gives the new pane, or says why there is none.
    pub fn open_beside(
        &mut self,
        ctx: &mut dyn Ctx,
        pane: PaneId,
        mark: &str,
        args: Vec<String>,
        percent: u16,
    ) -> Option<PaneId> {
        let mut command = vec![exe()];
        // The tool it is in `@in_place` when it stands in beside a pane,
        // by its mark where its program is another view's.
        let tool = match mark {
            CHECKS_VIEW => "checks".to_string(),
            super::again::CI_LOG => "ci-log".to_string(),
            _ => args.first().cloned().unwrap_or_default(),
        };
        command.extend(args);
        // The checks view and mission control's CI log follow, as the PR
        // and the ticket do; a link reader does by its link (`read_beside`).
        let follows = [PR_VIEW, TICKET_VIEW, CHECKS_VIEW, super::again::CI_LOG].contains(&mark);
        let marked = |ctx: &mut dyn Ctx, view: PaneId| {
            if let Some(slot) = ctx.pane_mut(view) {
                slot.opts.insert(mark.to_string(), "1".into());
                if follows {
                    slot.opts.insert(VIEW_FOLLOWS.into(), "1".into());
                }
            }
        };
        if crate::diff::in_place::is_view_mark(mark)
            && let Some(tab) = ctx.pane_tab(pane)
            && let Some(opened) = ctx.take_side_panel(tab, &tool, command.clone(), None)
        {
            return match opened {
                Ok(view) => {
                    marked(ctx, view);
                    Some(view)
                }
                Err(e) => {
                    ctx.say(None, &format!("Couldn't open it in the side panel: {e:#}"));
                    None
                }
            };
        }
        // The PR and the ticket show in Claude's place, as M-d
        // shows the diff (src/diff/in_place.rs), the key closing it giving
        // the place back; the header names what is shown.
        if mark == PR_VIEW || mark == TICKET_VIEW {
            return match ctx.open_in_place(pane, &tool, command, None) {
                Ok(view) => {
                    marked(ctx, view);
                    Some(view)
                }
                Err(e) => {
                    ctx.say(
                        None,
                        &format!("Couldn't open it in this pane's place: {e:#}"),
                    );
                    None
                }
            };
        }
        match ctx.split(
            pane,
            Direction::Right,
            None,
            Some(command),
            Some(percent),
            false,
        ) {
            Ok(view) => {
                marked(ctx, view);
                Some(view)
            }
            Err(e) => {
                ctx.say(
                    None,
                    &format!("Couldn't open a pane beside this one: {e:#}"),
                );
                None
            }
        }
    }

    /// Reads a link in the pane beside `pane`, in place of a link read
    /// there before (link-view.sh's `open`), or of what is beside a narrow
    /// lone pane (`open_beside`), the width the pane keeps carrying over.
    pub fn read_beside(&mut self, ctx: &mut dyn Ctx, pane: PaneId, url: &str) {
        let Some(tab) = ctx.pane(pane).map(|s| s.tab) else {
            return;
        };
        let mut target = pane;
        if ctx.beside(tab).is_none()
            && let Some(old) = self
                .marked_in(ctx, tab, LINK_VIEW)
                .filter(|old| ctx.runs_view(*old))
        {
            ctx.kill_pane(old);
            if old == pane {
                match ctx.tab(tab) {
                    Some(t) => target = t.active,
                    None => return,
                }
            }
        }
        if let Some(view) = self.open_beside(
            ctx,
            target,
            LINK_VIEW,
            vec!["link-view".into(), url.into()],
            LINK_PERCENT,
        ) && let Some(slot) = ctx.pane_mut(view)
        {
            slot.opts.insert(LINK_URL.into(), url.to_string());
            // A web page, a GitHub PR and a Linear issue follow, by the
            // link's address; a document, a note and Slack read once.
            if page::follows(url) {
                slot.opts.insert(VIEW_FOLLOWS.into(), "1".into());
            }
            let kind = page::kind_of(url, std::path::Path::new("")).ok();
            // A Linear link is read by the ticket view, which follows its
            // ticket here as M-i's does.
            if let Some(page::Kind::Ticket(id)) = kind {
                slot.opts.insert(TICKET_ID.into(), id);
                ctx.views_follow(None);
            }
        }
    }

    /// Whether M-v and M-i open the browser view rather than the PR and
    /// ticket views (Settings' `views_in_browser`, with the browser view on).
    pub(crate) fn views_in_browser() -> bool {
        crate::settings::is_on(crate::settings::Key::VIEWS_IN_BROWSER)
            && crate::settings::is_on(crate::settings::Key::BROWSER_VIEW)
    }

    /// M-v: the PR view in Claude's place, or closed (or the PR in the browser
    /// view, with `views_in_browser`). Beside a narrow
    /// lone pane, it takes the place of whatever is beside the pane
    /// (`open_beside`), the pane keeping its width (its cap after the diff
    /// or lazygit); closed, it leaves the columns empty.
    fn toggle_pr_view(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        if Self::views_in_browser() {
            return self.open_on_github(ctx, client, false, true);
        }
        let Some((pane, tab, _)) = Self::here(ctx, client) else {
            return;
        };
        if ctx.close_app_view(client, tab, Some(commands::PR_VIEW)) {
            return;
        }
        // One a terminal alone shows is no reason for the client to show
        // it, which draws its own.
        let open = self.marked_in(ctx, tab, PR_VIEW);
        if let Some(open) = open.filter(|p| !ctx.is_off_the_app(*p)) {
            if !ctx.shows_again(client, open) {
                ctx.kill_pane(open);
            }
            return;
        }
        // The work's, never Notes' beside it, which runs in your home.
        let dir = Self::side_dir(ctx, tab, pane);
        let pane = Self::work_pane(ctx, tab, pane);
        // A branch with no PR has its CI, which only the pane shows.
        if ctx.open_app_view(client, tab, pane, None)
            || open.is_some_and(|open| ctx.shows_again(client, open))
        {
            return;
        }
        self.open_pr_view(ctx, tab, pane, &dir);
    }

    /// The PR view beside `pane`, the work's pane of `tab` in `dir`, as M-v
    /// opens it; gives its pane.
    pub(crate) fn open_pr_view(
        &mut self,
        ctx: &mut dyn Ctx,
        tab: TabId,
        pane: PaneId,
        dir: &std::path::Path,
    ) -> Option<PaneId> {
        let dir = dir.to_string_lossy().into_owned();
        // A tab following several PRs opens on its current one, by its
        // number when it isn't its branch's (src/tabs/prs.rs).
        let mut command = vec!["pr-view".to_string()];
        if ctx.tab_prs(tab).len() > 1 {
            command.push("--several".into());
        }
        match ctx.tab_current_pr_elsewhere(tab) {
            Some(pr) => command.extend(["--pr".into(), pr.key()]),
            None => command.push(dir),
        }
        let opened = self.open_beside(ctx, pane, PR_VIEW, command, VIEW_PERCENT);
        // What the lookups know now is where the view starts following.
        ctx.views_follow(None);
        opened
    }

    /// The ticket a tab's work is on: one chosen for it (`@tab_ticket`),
    /// else its branch's (the GitHub issue it was started for or its
    /// Linear ticket, as repos.json's `tickets` says, none while it isn't
    /// set), else a ticket or project in a name you gave it, else one of
    /// the repository's kind in the label it shows. Reads
    /// git's and repos.json's files, so never on the drawing path.
    pub(crate) fn tab_ticket_at(
        &self,
        ctx: &dyn Ctx,
        tab: TabId,
        dir: &std::path::Path,
    ) -> Option<Ticket> {
        // One chosen of a service turned off since stands aside, so it never
        // keeps the branch's issue from opening, and comes last, so the keys
        // say its service is off rather than that there is none.
        let chosen = Self::chosen_ticket(ctx, tab);
        if let Some(on) = chosen.clone().filter(|c| c.source().is_on()) {
            return Some(on);
        }
        let kept = tickets::kept_known(dir);
        Self::tab_ticket_by(ctx, tab, dir, kept).or(chosen)
    }

    /// The ticket or project chosen for a tab, kept as `@tab_ticket`.
    pub(crate) fn chosen_ticket(ctx: &dyn Ctx, tab: TabId) -> Option<Ticket> {
        Ticket::parse(Self::chosen_ticket_kept(ctx, tab)?)
    }

    /// `@tab_ticket` as kept, read or not.
    fn chosen_ticket_kept(ctx: &dyn Ctx, tab: TabId) -> Option<&String> {
        ctx.tab(tab)?.opts.get(TAB_TICKET)
    }

    /// `tab_ticket_at` from the branch and names alone, by where the
    /// repository keeps its work.
    fn tab_ticket_by(
        ctx: &dyn Ctx,
        tab: TabId,
        dir: &std::path::Path,
        kept: Option<Kept>,
    ) -> Option<Ticket> {
        let t = ctx.tab(tab)?;
        let mut found = tickets::of_dir_all(dir, kept);
        found.extend(
            t.opts
                .get("@tab_name")
                .and_then(|n| tickets::in_name(n))
                .or_else(|| tickets::in_name(&t.name)),
        );
        // The label shown counts only as a ticket of the repository's own
        // source, whose kind it names; a name you gave counts whatever it is.
        found.extend(
            kept.and_then(Kept::source)
                .and_then(|s| s.in_name(&ctx.tab_label_without_pr_title(tab))),
        );
        tickets::first_on(found)
    }

    /// The Linear ticket a tab's work is on, for what reads Linear's
    /// tickets alone (the branch's ticket copied, its image): the one the
    /// branch names, whatever repos.json's `tickets` says, so a branch
    /// started for an issue still gives it; else one chosen for the tab;
    /// else one its names or label give.
    pub(crate) fn ticket_here(
        &self,
        ctx: &dyn Ctx,
        tab: TabId,
        dir: &std::path::Path,
    ) -> Option<String> {
        let names = || {
            let t = ctx.tab(tab)?;
            t.opts
                .get("@tab_name")
                .and_then(|n| tickets::linear::id_in_name(n))
                .or_else(|| tickets::linear::id_in_name(&t.name))
                .or_else(|| tickets::linear::id_in_name(&ctx.tab_label_without_pr_title(tab)))
        };
        tickets::linear::id_for_dir(dir)
            .or_else(|| Self::chosen_ticket(ctx, tab).and_then(Ticket::linear_id))
            .or_else(names)
    }

    /// Whether M-i has a ticket to open whose service is on, as
    /// `tab_ticket_at` finds one, from what the server holds alone: the
    /// branch tab naming last read and the tab's options and names. For
    /// the drawing path, which reads no file.
    pub(crate) fn ticket_known(&self, ctx: &dyn Ctx, tab: TabId) -> bool {
        Self::ticket_short_by(ctx, tab, false).is_some()
    }

    /// The ticket `ticket_known` finds, named short (`#12`, `ENG-42`); with
    /// `any`, else one chosen for the tab whose service is off (the phone's).
    pub(crate) fn ticket_short_by(ctx: &dyn Ctx, tab: TabId, any: bool) -> Option<String> {
        let t = ctx.tab(tab)?;
        let chosen = t.opts.get(TAB_TICKET).and_then(|v| Ticket::parse(v));
        // One chosen of a service turned off stands aside, as it does for M-i.
        if let Some(chosen) = chosen.as_ref().filter(|c| c.source().is_on()) {
            return Some(chosen.short());
        }
        let branch = ctx
            .tab_path(tab)
            .and_then(|d| ctx.part::<TabNames>().names.branch(d));
        let on: Vec<tickets::Source> = tickets::Source::all().filter(|s| s.is_on()).collect();
        // The branch first, by each source on, then the names.
        let in_branch = || {
            on.iter()
                .find_map(|s| branch.and_then(|b| s.short_in_branch(b)))
        };
        let in_names = || {
            on.iter().find_map(|s| {
                t.opts
                    .get("@tab_name")
                    .and_then(|n| s.in_name(n))
                    .or_else(|| s.in_name(&t.name))
                    .or_else(|| s.in_name(&ctx.tab_label_without_pr_title(tab)))
                    .map(|found| found.short())
            })
        };
        let off = || chosen.filter(|_| any).map(|c| c.short());
        in_branch().or_else(in_names).or_else(off)
    }

    /// M-i: the tab's ticket in Claude's place, or closed; with none
    /// found, yours to choose one from.
    fn toggle_ticket_view(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        if Self::views_in_browser() {
            return self.open_ticket(ctx, client, true);
        }
        let Some((pane, tab, _)) = Self::here(ctx, client) else {
            return;
        };
        let dir = Self::side_dir(ctx, tab, pane);
        // Closed as M-w closes a pane: a shell in its place when it is the
        // tab's last, so the tab and the ticket chosen for it stay.
        if ctx.close_app_view(client, tab, Some(commands::TICKET_VIEW)) {
            return;
        }
        let open = self.marked_in(ctx, tab, TICKET_VIEW);
        if let Some(open) = open.filter(|p| !ctx.is_off_the_app(*p)) {
            if !ctx.shows_again(client, open) {
                Self::close_view(ctx, open);
            }
            return;
        }
        // The picker lists the tickets of the repository's source
        // (`tickets::picks_from`). One of a source turned off counts as
        // none when that source can offer a choice.
        let source = tickets::picks_from(tickets::kept_known(&dir));
        let picks = source.is_on();
        let found = self
            .tab_ticket_at(ctx, tab, &dir)
            .filter(|f| f.source().is_on() || !picks);
        let Some(found) = found else {
            if open.is_some_and(|open| ctx.shows_again(client, open)) {
                return;
            }
            if picks {
                self.choose_ticket(ctx, client, tab, true);
            } else if let Some(said) = source.off_said() {
                ctx.say(Some(client), said);
            } else {
                let words = tickets::none_words(&dir, "No ticket or GitHub issue for this tab");
                ctx.say(Some(client), &words);
            }
            return;
        };
        if !found.source().is_on() {
            self.service_off(ctx, client, found.source().key());
            return;
        }
        // Beside the work, never in Notes' place.
        let anchor = Self::work_pane(ctx, tab, pane);
        let is_project = matches!(found, Ticket::Project(_));
        if !is_project && ctx.open_app_view(client, tab, anchor, Some(found.arg())) {
            return;
        }
        if open.is_some_and(|open| ctx.shows_again(client, open)) {
            return;
        }
        self.open_ticket_view(ctx, anchor, found);
    }

    /// The ticket view for `found` beside `pane`; gives its pane.
    pub(crate) fn open_ticket_view(
        &mut self,
        ctx: &mut dyn Ctx,
        pane: PaneId,
        found: Ticket,
    ) -> Option<PaneId> {
        let arg = found.arg();
        let view = self.open_beside(
            ctx,
            pane,
            TICKET_VIEW,
            vec!["ticket-view".into(), "--ticket".into(), arg.clone()],
            VIEW_PERCENT,
        );
        if let Some(slot) = view.and_then(|v| ctx.pane_mut(v)) {
            slot.opts.insert(TICKET_ID.into(), arg);
        }
        ctx.views_follow(None);
        view
    }

    /// "Choose this tab's ticket or project…": your Linear tickets and
    /// projects, most recently created first, or, in a repository whose
    /// `tickets` is `github`, its open GitHub issues, those assigned to you
    /// first, read off the task while it says so; the one chosen kept on the
    /// tab (`@tab_ticket`, saved with the layout), and with `open` its view
    /// opened. Esc changes nothing.
    pub(crate) fn choose_ticket(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        tab: TabId,
        open: bool,
    ) {
        if !ctx.tabs().contains_key(&tab) {
            return;
        }
        // The work the tab is on as it is asked, its work pane's directory
        // as it is now (the tab's name may not have caught up with a `cd`
        // yet): a tab handed to other work meanwhile (its directory changed)
        // takes no ticket chosen for the old.
        let live = move |server: &dyn Ctx| {
            server
                .tab(tab)
                .and_then(|t| {
                    server.pane_dir(crate::views::Views::work_pane(server, tab, t.active))
                })
                .or_else(|| server.tab_path(tab).map(std::path::Path::to_path_buf))
        };
        let work = live(ctx);
        let source = tickets::picks_from(work.as_deref().and_then(tickets::kept_known));
        let words = source.choosing();
        let dir = work.clone();
        let moved_on = move |server: &mut dyn Ctx, client: ClientId| {
            let now = live(server);
            let moved = now != work;
            if moved {
                let n = server.tab_number(tab);
                server.say(
                    Some(client),
                    &format!("Tab {n} moved on to other work, so no ticket was chosen for it"),
                );
            }
            moved
        };
        let moved_on_again = moved_on.clone();
        // With its source off, the source isn't asked: only a choice made
        // before can be let go.
        let ask = source.is_on();
        if ask {
            ctx.say(Some(client), words.getting);
        } else if Self::chosen_ticket_kept(ctx, tab).is_none() {
            match source.off_said() {
                Some(said) => ctx.say(Some(client), said),
                None => self.service_off(ctx, client, source.key()),
            }
            return;
        }
        ctx.off_task(
            client,
            move || {
                if ask {
                    util::block_on(source.yours(dir.as_deref()))
                } else {
                    Ok(tickets::Lists::default())
                }
            },
            move |server, client, found| {
                server.unsay(client);
                if moved_on(server, client) {
                    return;
                }
                // One chosen before can be let go, the branch and the names
                // deciding again, whatever Linear answered.
                let chosen_before = server
                    .tab(tab)
                    .is_some_and(|t| t.opts.contains_key(TAB_TICKET));
                let mut why_empty = None;
                let rows = match found {
                    Ok(lists) if !lists.found.is_empty() || chosen_before => {
                        if !lists.missing.is_empty() {
                            why_empty = Some(lists.missing.join(" "));
                        }
                        lists.found
                    }
                    Ok(_) => {
                        server.say(Some(client), words.none);
                        return;
                    }
                    // Said at the top of the picker, which still lets the
                    // chosen ticket go.
                    Err(e) if chosen_before => {
                        why_empty = Some(e);
                        Vec::new()
                    }
                    Err(e) => {
                        let what = words.list;
                        server.say(Some(client), &format!("Couldn't get {what}.\n\n{e:#}"));
                        return;
                    }
                };
                let automatic = chosen_before
                    .then(|| PickItem::new("Automatic: from its branch or its name", AUTOMATIC));
                let items = automatic
                    .into_iter()
                    .chain(
                        rows.into_iter()
                            .map(|r| PickItem::new(r.row, r.ticket.arg())),
                    )
                    .collect();
                // Named by the tab's number, since Linear may answer after
                // you've gone to another tab.
                let what = words.one;
                let title = format!("Tab {}'s {what}", server.tab_number(tab));
                let mut picker = Picker::new(title, items).keep_order();
                if let Some(why) = why_empty {
                    picker = picker.header(why);
                }
                // A box about the tab: beside a narrow lone pane where it fits.
                server.about_tab(client, tab, move |s| {
                    s.pick(client, picker, move |server, client, picked| {
                        let Some(picked) = picked else {
                            return;
                        };
                        if moved_on_again(server, client) {
                            return;
                        }
                        let chosen = Ticket::parse(&picked.value);
                        let automatic = picked.value == AUTOMATIC;
                        if chosen.is_none() && !automatic {
                            return;
                        }
                        // Its service turned off while the picker was open
                        // takes nothing from it.
                        if let Some(c) = chosen.as_ref().filter(|c| !c.source().is_on()) {
                            server.with(|this: &mut crate::views::Views, ctx| {
                                this.service_off(ctx, client, c.source().key())
                            });
                            return;
                        }
                        // A view showing the ticket before closes, so none shows
                        // one M-l no longer opens; the tab's last pane is read
                        // again in place rather than closing the tab.
                        // A view parked under another tool counts too, so
                        // none comes back showing the old ticket.
                        let shown = crate::views::Views::ticket_views_shown(server, tab);
                        let was_open = shown.first().copied();
                        let parked: Vec<PaneId> = server
                            .panes()
                            .iter()
                            .filter(|(p, s)| {
                                s.tab == tab
                                    && !shown.contains(p)
                                    && s.opts.get(TICKET_VIEW).is_some_and(|v| v == "1")
                            })
                            .map(|(p, _)| *p)
                            .collect();
                        for view in shown {
                            match &chosen {
                                Some(c) => server.with(|this: &mut crate::views::Views, ctx| {
                                    this.read_view_again(ctx, view, Some(c.clone()))
                                }),
                                // Let go, the view closes as M-w closes a pane,
                                // a shell in its place when it is the tab's last.
                                None => {
                                    server.with(|_: &mut crate::views::Views, ctx| {
                                        Self::close_view(ctx, view)
                                    });
                                    if let Some(slot) = server.pane_mut(view) {
                                        slot.opts.remove(TICKET_VIEW);
                                    }
                                }
                            }
                        }
                        // The macOS app's own shows no project.
                        let is_project = matches!(chosen, Some(Ticket::Project(_)));
                        let arg = chosen.as_ref().filter(|_| !is_project).map(Ticket::arg);
                        let in_app = server.app_views_on_ticket(tab, arg.as_deref());
                        let open = open || is_project && in_app.contains(&client);
                        if !parked.is_empty() {
                            let again = chosen.clone().or_else(|| {
                                let dir = server.tab_path(tab)?.to_path_buf();
                                let t = server.tab_mut(tab)?;
                                t.opts.remove(TAB_TICKET);
                                server
                                    .tab_ticket_at(tab, &dir)
                                    .filter(|t| t.source().is_on())
                            });
                            // With nothing to show, a parked view is left to
                            // its tool, never a shell standing in its marks.
                            if again.is_some() {
                                for view in parked {
                                    server.with(|this: &mut crate::views::Views, ctx| {
                                        this.read_view_again(ctx, view, again.clone())
                                    });
                                }
                            }
                        }
                        if automatic {
                            if let Some(t) = server.tab_mut(tab) {
                                t.opts.remove(TAB_TICKET);
                            }
                            server.dirty_tab(tab);
                            let n = server.tab_number(tab);
                            server.say(
                                Some(client),
                                &format!(
                                    "Tab {n}'s ticket comes from its branch or its name again"
                                ),
                            );
                            return;
                        }
                        let Some(chosen) = chosen else {
                            return;
                        };
                        let Some(t) = server.tab_mut(tab) else {
                            return;
                        };
                        t.opts.insert(TAB_TICKET.into(), chosen.arg());
                        server.dirty_tab(tab);
                        let pane = server
                            .tab(tab)
                            .map(|t| crate::views::Views::work_pane(server, tab, t.active));
                        let replaced = was_open.is_some_and(|v| server.panes().contains_key(&v));
                        match pane {
                            Some(pane) if !replaced && (open || was_open.is_some()) => {
                                if arg.is_none() || !server.open_app_view(client, tab, pane, arg) {
                                    server.with(|this: &mut crate::views::Views, ctx| {
                                        this.open_ticket_view(ctx, pane, chosen)
                                    });
                                }
                            }
                            _ => server.say(
                                Some(client),
                                &format!(
                                    "Tab {}'s ticket is {}",
                                    server.tab_number(tab),
                                    chosen.shown()
                                ),
                            ),
                        }
                    })
                });
            },
        );
    }

    /// Says something on `client` from off the task.
    fn say_later(tx: &Answers, client: ClientId, text: String) {
        tx.send(Event::to::<Views>(ViewsEvent::Say { client, text }));
    }

    /// `open_link` from a task off the server's.
    fn open_link_later(tx: &Answers, client: ClientId, url: String) {
        Self::open_where_later(tx, client, url, false);
    }

    /// A link opened later, in the browser view beside the client's pane
    /// when `beside`, else as `open_link` opens one.
    fn open_where_later(tx: &Answers, client: ClientId, url: String, beside: bool) {
        tx.send(Event::to::<Views>(ViewsEvent::Open {
            client,
            url,
            beside,
        }));
    }

    /// A link in the browser view beside the client's pane when `beside`
    /// (`browser::serve::open`, which says why it can't), else in the
    /// desktop's browser as `open_link` opens it.
    fn open_link_where(&mut self, ctx: &mut dyn Ctx, client: ClientId, url: String, beside: bool) {
        #[cfg(feature = "browser")]
        if beside {
            let Some((pane, tab, _)) = Self::here(ctx, client) else {
                return;
            };
            let opened = crate::browser::check_address(&url).and_then(|u| {
                crate::browser::serve::open(
                    ctx,
                    Some(client),
                    tab,
                    pane,
                    &u,
                    crate::browser::serve::Opening::ByYou,
                )
            });
            if let Err(e) = opened {
                ctx.say(Some(client), &e);
            }
            return;
        }
        let _ = beside;
        self.open_link(ctx, client, url);
    }

    /// M-p's "Open a link from this pane in a browser in the side panel":
    /// the links `pick_link` lists, the one chosen in the browser view.
    fn pick_link_beside(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let Some((pane, tab, _)) = Self::here(ctx, client) else {
            return;
        };
        let shown = match self.links_in_front(ctx, client, pane) {
            Ok(found) => found,
            Err(why) => return ctx.say(Some(client), &why),
        };
        let picker = Picker::new("Open a link in the side panel", rows(&shown))
            .named("links")
            .prompt("Open: ")
            .exact();
        self.about_here(ctx, client, tab, move |s| {
            s.pick_also(client, picker, move |server, client, picked| {
                let Some((picked, _)) = picked else {
                    return;
                };
                server.with(|this: &mut crate::views::Views, ctx| {
                    this.open_link_where(ctx, client, picked.value, true)
                })
            })
        });
    }

    /// The one way the server opens a link (src/links.rs): where it is going
    /// said on the client ("Opening github.com in Chrome · Work…") until the
    /// browser comes to the front, since a profile's Chrome can take seconds
    /// to start; then the message closes, or says the browser hasn't shown
    /// it yet, or why it couldn't open. Off a runtime (a unit test),
    /// nothing opens.
    pub(crate) fn open_link(&mut self, ctx: &mut dyn Ctx, client: ClientId, url: String) {
        let Ok(runtime) = tokio::runtime::Handle::try_current() else {
            return;
        };
        let tx = ctx.answers(client);
        runtime.spawn_blocking(move || {
            let words = links::opening_words(&url, &links::Via::Link);
            tx.send(Event::to::<Views>(ViewsEvent::Opening {
                client,
                words: words.clone(),
            }));
            let shown = links::open_url_watched(&url, &links::Via::Link).map_err(|e| e.to_string());
            tx.send(Event::to::<Views>(ViewsEvent::Opened {
                client,
                words,
                shown,
            }));
        });
    }

    /// A link has opened: its message closed while it is still the one
    /// shown, else left to what took its place.
    fn link_opened(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        words: &str,
        shown: Result<bool, String>,
    ) {
        if !ctx.clients().contains_key(&client) {
            return;
        }
        let shown_now = ctx.message_shown(client);
        // Its spaces run together, as a message shows them.
        let one_line = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        let ours = shown_now.as_deref().map(one_line) == Some(one_line(words));
        let nothing_else = ours || shown_now.is_none();
        match shown {
            Ok(true) if ours => ctx.unsay(client),
            Ok(true) => {}
            Ok(false) if nothing_else => {
                let browser = if words.contains(" in Chrome") {
                    "Chrome"
                } else {
                    "The browser"
                };
                ctx.say_for(
                    Some(client),
                    &format!("{words}\n\n{browser} hasn't shown it yet."),
                    60,
                );
            }
            Ok(false) => {}
            Err(why) => ctx.say(Some(client), &format!("Couldn't open it.\n\n{why}")),
        }
    }

    /// M-r: the branch's PR in the browser, else its repository when the
    /// branch has no PR yet; with `repo`, the repository (M-p's "Open the
    /// repository in the browser"). Why it can't, said.
    fn open_on_github(&mut self, ctx: &mut dyn Ctx, client: ClientId, repo: bool, beside: bool) {
        let Some((_, _, dir)) = Self::here(ctx, client) else {
            return;
        };
        let tx = ctx.answers(client);
        tokio::spawn(async move {
            let what = if repo { "the repository" } else { "the PR" };
            let repo_url = |r: github::Repo| format!("https://github.com/{r}");
            let url = if repo {
                github::repo_of(&dir)
                    .await
                    .map(repo_url)
                    .map_err(|e| e.to_string())
            } else {
                match github::pr_for_branch(&dir, "open on GitHub").await {
                    Ok(Some(pr)) => Ok(pr.url),
                    // A branch with no PR yet: its repository, and a word
                    // saying why that and not the PR.
                    Ok(None) => {
                        let branch = crate::tabs::git::locate(&dir)
                            .map(|p| p.branch)
                            .unwrap_or_else(|| "(none)".into());
                        let opened = github::repo_of(&dir).await.map(repo_url);
                        if opened.is_ok() {
                            Self::say_later(
                                &tx,
                                client,
                                format!(
                                    "Branch {branch} has no PR yet, so its repository opened instead."
                                ),
                            );
                        }
                        opened.map_err(|e| e.to_string())
                    }
                    // In gh-open.sh's words rather than GitHub's.
                    Err(e) if net::kind_of(&e) == Some(&ErrorKind::NotFound) => {
                        let at = github::repo_of(&dir)
                            .await
                            .map(|r| format!("github.com/{r}"))
                            .unwrap_or_else(|_| "the remote".into());
                        Err(format!(
                            "GitHub has no repository at {at},\nor you can't see it with the token Switchboard signs in with."
                        ))
                    }
                    Err(e) => Err(e.to_string()),
                }
            };
            match url {
                Ok(url) => Self::open_where_later(&tx, client, url, beside),
                Err(why) => Self::say_later(&tx, client, format!("Can't open {what}.\n\n{why}")),
            }
        });
    }

    /// M-l: the tab's ticket in the browser: its GitHub issue at once, its
    /// Linear ticket or project where Linear says it is.
    fn open_ticket(&mut self, ctx: &mut dyn Ctx, client: ClientId, beside: bool) {
        let Some((pane, tab, _)) = Self::here(ctx, client) else {
            return;
        };
        let dir = Self::work_dir(ctx, tab, pane);
        // The ticket a view shows, so M-l opens what is on the screen: the
        // focused pane's (a ticket view, or a link view reading a ticket),
        // else the tab's ticket view.
        let shown_in = |view: PaneId| {
            let arg = ctx.pane(view)?.opts.get(TICKET_ID)?;
            Ticket::parse(arg).filter(|t| t.source().is_on())
        };
        let (of_the_app, has_keys) = Self::ticket_of_the_app(ctx, client);
        // A link view reading a ticket opens the link it reads, in the
        // workspace it names.
        let link_view = ctx
            .pane(pane)
            .is_some_and(|s| s.opts.get(LINK_VIEW).is_some_and(|v| v == "1"));
        if link_view
            && !has_keys
            && shown_in(pane).is_some()
            && let Some(url) = ctx.pane(pane).and_then(|s| s.opts.get(LINK_URL)).cloned()
        {
            self.open_link_where(ctx, client, url, beside);
            return;
        }
        // The tab's ticket view counts only while it is on screen: a
        // zoomed tab shows its pane in front alone.
        let zoomed = ctx.tab(tab).is_some_and(|t| t.zoomed);
        let focused = shown_in(pane).filter(|_| !has_keys);
        let shown = focused.or(of_the_app).or_else(|| {
            Self::ticket_views_shown(ctx, tab)
                .into_iter()
                .filter(|_| !zoomed)
                .find_map(shown_in)
        });
        let Some(found) = shown.or_else(|| self.tab_ticket_at(ctx, tab, &dir)) else {
            let words = tickets::none_words(&dir, "No ticket or GitHub issue for this tab");
            ctx.say(Some(client), &words);
            return;
        };
        if !found.source().is_on() {
            self.service_off(ctx, client, found.source().key());
            return;
        }
        self.open_ticket_link(ctx, client, found, beside);
    }

    /// A Linear ticket by its ID in the browser (M-p's "Open a Linear
    /// ticket in the browser by ID"), as M-l opens one.
    pub(crate) fn open_ticket_id(&mut self, ctx: &mut dyn Ctx, client: ClientId, id: String) {
        self.open_ticket_link(ctx, client, Ticket::Linear(id), false);
    }

    /// A ticket in the browser: at its link when it is known without
    /// asking (`Ticket::link_now`), else where its source says it is.
    fn open_ticket_link(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        found: Ticket,
        beside: bool,
    ) {
        if let Some(url) = found.link_now() {
            self.open_link_where(ctx, client, url, beside);
            return;
        }
        let tx = ctx.answers(client);
        tokio::spawn(async move {
            match found.link("M-l open ticket").await {
                Ok(Some(url)) => Self::open_where_later(&tx, client, url, beside),
                Ok(None) => Self::say_later(&tx, client, found.no_link_words()),
                Err(e) => {
                    let id = found.shown();
                    Self::say_later(&tx, client, format!("Can't open {id}.\n\n{e:#}"))
                }
            }
        });
    }

    /// Copies `text` to the client's clipboard and says so, as
    /// branch-copy.sh did.
    fn copy_said(&mut self, ctx: &mut dyn Ctx, client: ClientId, text: &str) {
        ctx.to_clipboard(Some(client), text);
        ctx.say(Some(client), &format!("Copied {text}"));
    }

    /// M-p's "Copy the branch's ticket ID" and, with `url`, its link: the
    /// tab's ticket as M-i finds it, a GitHub issue as `#12` and its link,
    /// a Linear ticket's link at the workspace written down, else where
    /// Linear says the ticket is.
    fn copy_ticket(&mut self, ctx: &mut dyn Ctx, client: ClientId, url: bool) {
        let Some((_, tab, dir)) = Self::here(ctx, client) else {
            return;
        };
        // A project, or none of the source's: the Linear ticket the branch
        // or the tab's names give, as before there were other sources.
        let found = match self.tab_ticket_at(ctx, tab, &dir).filter(Ticket::copied) {
            Some(found) => found,
            None => match self.ticket_here(ctx, tab, &dir) {
                Some(id) => Ticket::Linear(id),
                None => {
                    ctx.say(Some(client), "No ticket in this branch or tab name");
                    return;
                }
            },
        };
        if !url {
            self.copy_said(ctx, client, &found.short());
            return;
        }
        if let Some(link) = found.link_now() {
            self.copy_said(ctx, client, &link);
            return;
        }
        let tx = ctx.answers(client);
        tokio::spawn(async move {
            let said = match found.link("copy the ticket's URL").await {
                Ok(Some(text)) => {
                    tx.send(Event::to::<Views>(ViewsEvent::Copy { client, text }));
                    return;
                }
                Ok(None) => found.no_link_words(),
                Err(e) => format!("Can't copy {}'s URL.\n\n{e}", found.shown()),
            };
            Self::say_later(&tx, client, said);
        });
    }

    /// M-p's "Copy the branch's PR number" and, with `url`, its link.
    fn copy_pr(&mut self, ctx: &mut dyn Ctx, client: ClientId, url: bool) {
        let Some((_, _, dir)) = Self::here(ctx, client) else {
            return;
        };
        let tx = ctx.answers(client);
        tokio::spawn(async move {
            let said = match github::pr_for_branch(&dir, "copy the PR").await {
                Ok(Some(pr)) => {
                    let text = if url { pr.url } else { pr.number.to_string() };
                    tx.send(Event::to::<Views>(ViewsEvent::Copy { client, text }));
                    return;
                }
                Ok(None) => "This branch has no pull request.".to_string(),
                Err(e) => format!("Can't copy the PR.\n\n{e:#}"),
            };
            Self::say_later(&tx, client, said);
        });
    }

    /// M-p's "Open the repository's merge queue in the browser": the queue
    /// of the branch's PR's base, else of the repository's default branch.
    fn open_merge_queue(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let Some((_, _, dir)) = Self::here(ctx, client) else {
            return;
        };
        let tx = ctx.answers(client);
        tokio::spawn(async move {
            let source = "open the merge queue";
            let queue = match github::pr_for_branch(&dir, source).await {
                Ok(Some(pr)) => match pr.url.rsplit_once("/pull/") {
                    Some((repo, _)) if !pr.base_ref_name.is_empty() => {
                        Ok(format!("{repo}/queue/{}", pr.base_ref_name))
                    }
                    _ => Err("GitHub didn't say which branch's queue to open.".to_string()),
                },
                Ok(None) => match github::repo_of(&dir).await {
                    Ok(repo) => github::default_branch(&repo, source)
                        .await
                        .map(|base| format!("https://github.com/{repo}/queue/{base}"))
                        .map_err(|e| format!("{e:#}")),
                    Err(e) => Err(format!("{e:#}")),
                },
                Err(e) => Err(format!("{e:#}")),
            };
            match queue {
                Ok(url) => Self::open_link_later(&tx, client, url),
                Err(why) => {
                    Self::say_later(&tx, client, format!("Can't open the merge queue.\n\n{why}"))
                }
            }
        });
    }

    /// M-p's "Open the branch's Linear project in the browser": the project
    /// Linear says the branch's ticket is in, and why not when it can't.
    fn open_project(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let Some((_, tab, dir)) = Self::here(ctx, client) else {
            return;
        };
        let Some(id) = self.ticket_here(ctx, tab, &dir) else {
            ctx.say(
                Some(client),
                "No Linear ticket in this branch or tab name, so there's no project to open.",
            );
            return;
        };
        ctx.say(
            Some(client),
            &format!("Looking up the Linear project for {id}..."),
        );
        let tx = ctx.answers(client);
        tokio::spawn(async move {
            let said = match linear::project_url(&id, "open the ticket's project").await {
                Ok(Some(url)) => {
                    Self::open_link_later(&tx, client, url);
                    return;
                }
                Ok(None) => format!("{id} isn't in a Linear project."),
                Err(e) if net::kind_of(&e) == Some(&ErrorKind::NotFound) => {
                    format!("Linear has no ticket {id}, so there's no project to open.")
                }
                Err(e) => format!("Can't look up the Linear project for {id}.\n\n{e:#}"),
            };
            Self::say_later(&tx, client, said);
        });
    }

    /// The PR view's "See the failing checks": the branch's failing checks
    /// in a pane beside the view, as pr-ready.sh opened them.
    fn failing_checks(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let Some((pane, tab, dir)) = Self::here(ctx, client) else {
            return;
        };
        // The PR view's own checkout, asked from it; else the work's.
        let from_view = ctx.pane_marked(pane, PR_VIEW);
        let dir = if from_view {
            dir
        } else {
            Self::side_dir(ctx, tab, pane)
        };
        let dir = dir.to_string_lossy().into_owned();
        self.open_beside(
            ctx,
            pane,
            CHECKS_VIEW,
            vec!["pr-view".into(), "--checks".into(), dir],
            LINK_PERCENT,
        );
    }

    /// `/resolve-conflicts` typed into the tab's Claude, the focus put
    /// there for you to press Enter, since whatever is in its prompt
    /// already can't be seen from here (pr-ready.sh's `resolve_in_tab`).
    fn resolve_in_tab(&mut self, ctx: &mut dyn Ctx, client: ClientId, tab: TabId) {
        // A review tab's Claude works from the main clone, and the PR is
        // its author's to rebase: nothing here is the branch to resolve.
        let reviewing = ctx
            .tab(tab)
            .and_then(|t| t.opts.get(crate::mux::server::TAB_DIR))
            .is_some_and(|d| crate::trust::in_review_dir(std::path::Path::new(d)));
        if reviewing {
            ctx.say(
                Some(client),
                "This tab reviews someone else's PR, whose branch is its author's: its conflicts are theirs to resolve, and its Claude works from your main clone.",
            );
            return;
        }
        // Claude parked behind the PR view (in its place) is
        // given its place back first, as M-c would.
        let claude = ctx
            .panes_with_parked(tab)
            .into_iter()
            .find(|p| ctx.runs_claude(*p));
        if let Some(pane) = claude {
            ctx.close_app_view(client, tab, None);
            for _ in 0..ctx.panes().len() {
                match ctx.in_front_of(pane).filter(|_| ctx.parked(pane)) {
                    Some(tool) => ctx.kill_pane(tool),
                    None => break,
                }
            }
        }
        match claude {
            Some(pane) => {
                ctx.type_into_claude(
                    pane,
                    vec![crate::agent::screen::Press::Text(
                        "/resolve-conflicts".into(),
                    )],
                );
                ctx.focus_pane(pane);
            }
            None => ctx.say(Some(client), "No Claude in this tab to resolve them."),
        }
    }

    /// M-S-f: M-F's box (`SearchBox`), its chips as the last M-F left
    /// them; `typed` is a scope's prefix the palette's per-source commands
    /// start it with. Enter on a row reads it beside the pane the search
    /// started from, and Ctrl-O opens a web link in the browser instead,
    /// as search.sh's did. A tab chosen is gone to, Ctrl-O bringing up copy
    /// mode on its match.
    fn search_everything(&mut self, ctx: &mut dyn Ctx, client: ClientId, typed: &str) {
        if !settings::is_on(Key::SEARCH_EVERYTHING) {
            ctx.say(
                Some(client),
                "Search everything is off in Settings (Integrations).",
            );
            return;
        }
        let pane = ctx.current_pane(client);
        let caps = ctx
            .clients()
            .get(&client)
            .is_some_and(|c| crate::mux::graphics::round_ends(&c.term));
        let search_box = SearchBox::new(
            client,
            ctx.queue(),
            pane,
            search::available(),
            &search::read_off(),
            typed,
            caps,
        )
        .with_resize_keys(Self::side_resize_keys(ctx));
        let then: crate::mux::part::Then = Box::new(move |server, client, outcome| {
            let (picked, browser) = match outcome {
                Outcome::Picked(p) => (p, false),
                Outcome::PickedAlso(p) => (p, true),
                _ => return,
            };
            let typed = picked.query.trim().to_lowercase();
            if let Some(at) = search::tab_of(&picked.value) {
                match (at.pane, at.said, browser) {
                    (_, Some(said), false) => {
                        server.with(|this: &mut crate::history::Histories, ctx| {
                            this.at(ctx, client, at.tab, said)
                        })
                    }
                    (Some(pane), None, true) => {
                        server.mission_go_to_match(client, at.tab, pane, &typed)
                    }
                    _ => server.mission_go(client, at.tab),
                }
                return;
            }
            let web = picked.value.starts_with("https://") || picked.value.starts_with("http://");
            // What can't be read here (a Slack message) opens instead.
            if (browser && web)
                || page::kind_of(&picked.value, &page::notes_dir()) == Ok(page::Kind::Slack)
            {
                server.with(|this: &mut crate::views::Views, ctx| {
                    this.open_link(ctx, client, picked.value)
                });
                return;
            }
            let pane = pane
                .filter(|p| server.panes().contains_key(p))
                .or_else(|| server.current_pane(client));
            if let Some(pane) = pane {
                server.with(|this: &mut crate::views::Views, ctx| {
                    this.read_beside(ctx, pane, &picked.value)
                });
            }
        });
        ctx.open(client, Box::new(search_box), Some(then));
    }

    /// The keys bound to moving a pane's divider left or right, each with
    /// its columns (right positive), for a box with panes side by side.
    fn side_resize_keys(ctx: &dyn Ctx) -> Vec<(crate::mux::input::Key, isize)> {
        use crate::mux::Direction;
        use crate::mux::keys::Action;
        ctx.bindings()
            .root
            .iter()
            .filter_map(|(key, action)| match action {
                Action::Resize(Direction::Left, n) => Some((*key, -(*n as isize))),
                Action::Resize(Direction::Right, n) => Some((*key, *n as isize)),
                _ => None,
            })
            .collect()
    }

    /// Asks each source M-F's box names for `query`, each answering with
    /// `ViewsEvent::Found` as it is done; a source whose setting is off is
    /// sent nothing, whatever the box asks.
    fn search_ask(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        id: u64,
        query: String,
        sources: Vec<Source>,
        pane: Option<PaneId>,
    ) {
        let on = search::available();
        // The repositories the tabs are in, for GitHub's.
        let mut dirs: Vec<PathBuf> = Vec::new();
        if sources.contains(&Source::GitHub) {
            for p in ctx.panes().keys() {
                if let Some(dir) = ctx.pane_dir(*p)
                    && !dirs.contains(&dir)
                {
                    dirs.push(dir);
                }
            }
        }
        for source in sources.into_iter().filter(|s| on.contains(s)) {
            let tx = ctx.queue();
            let q = query.clone();
            let send = move |rows: Vec<Found>| {
                let _ = tx.send(Event::to::<Views>(ViewsEvent::Found {
                    client,
                    search: id,
                    source,
                    rows,
                }));
            };
            // A source that fails says why in a row of its own, which
            // reads nothing when chosen.
            let said = move |why: String| {
                vec![Found {
                    source,
                    text: why,
                    detail: String::new(),
                    link: String::new(),
                    context: search::Context::default(),
                }]
            };
            match source {
                Source::Tabs => {
                    let (open, copies) = self.tabs_to_search(ctx, pane);
                    let text = q.trim().to_lowercase();
                    let files: Vec<PathBuf> = open
                        .iter()
                        .filter_map(|t| Some(t.claude.as_ref()?.1.clone()))
                        .collect();
                    tokio::task::spawn_blocking(move || {
                        let found = crate::mission::pane_search::search(&copies, &text);
                        let said = super::conversation::search(&files, &text);
                        send(search::tabs(&open, &text, &found, &said, util::now_secs()))
                    });
                }
                Source::Notes => {
                    let dir = page::notes_dir();
                    tokio::task::spawn_blocking(move || send(search::notes(&dir, &q)));
                }
                Source::Linear => {
                    tokio::spawn(
                        async move { send(search::linear(&q).await.unwrap_or_else(said)) },
                    );
                }
                Source::GitHub => {
                    let dirs = dirs.clone();
                    tokio::spawn(async move {
                        send(search::github(&q, dirs).await.unwrap_or_else(said))
                    });
                }
                Source::Slack => {
                    tokio::spawn(async move { send(search::slack(&q).await.unwrap_or_else(said)) });
                }
            }
        }
    }

    /// A tab's Claude pane and its session's transcript, as the hooks or
    /// the sidebar's last read named it, the tab's active pane first.
    pub(crate) fn transcript_in(ctx: &dyn Ctx, tab: TabId) -> Option<(PaneId, PathBuf)> {
        let active = ctx.tab(tab).map(|t| t.active);
        ctx.tab_panes(tab)
            .into_iter()
            .filter_map(|p| {
                let file = ctx
                    .part::<crate::history::Histories>()
                    .get(p)
                    .and_then(|r| r.transcript.clone())
                    .or_else(|| ctx.sidebar_row(p)?.transcript.clone())?;
                Some((p, file))
            })
            .max_by_key(|(p, _)| Some(*p) == active)
    }

    /// What search everything's Tabs source reads, copied on the server's
    /// task to be searched off it: the open tabs in the order they are
    /// listed, the one `from` is in marked, but not the Notifications
    /// window, with `tab_search_conversation` on each one's Claude
    /// transcript, and with `tab_search_panes` on their panes' screens and
    /// the last `tab_search_lines` of their scrollback, as M-j's picker
    /// reads them.
    fn tabs_to_search(
        &self,
        ctx: &dyn Ctx,
        from: Option<PaneId>,
    ) -> (
        Vec<search::OpenTab>,
        Vec<crate::mission::pane_search::Copied>,
    ) {
        let here = from.and_then(|p| ctx.pane(p)).map(|s| s.tab);
        let conversations = settings::is_on(Key::TAB_SEARCH_CONVERSATION);
        let open: Vec<search::OpenTab> = ctx
            .sessions()
            .iter()
            .flat_map(|s| s.tabs.iter().copied())
            .filter(|t| ctx.tab_number(*t) != 0)
            .map(|tab| search::OpenTab {
                tab,
                number: ctx.tab_number(tab),
                label: ctx.tab_label(tab),
                here: Some(tab) == here,
                claude: conversations
                    .then(|| Self::transcript_in(ctx, tab))
                    .flatten(),
            })
            .collect();
        if !settings::is_on(Key::TAB_SEARCH_PANES) {
            return (open, Vec::new());
        }
        let lines = crate::mission::pane_search::lines_setting(
            settings::cached(Key::TAB_SEARCH_LINES).as_ref(),
        );
        let copies = ctx
            .searchable_panes()
            .into_iter()
            .filter(|(_, slot)| open.iter().any(|t| t.tab == slot.tab))
            .map(|(pane, slot)| crate::mission::pane_search::Copied {
                tab: slot.tab,
                pane,
                lines: std::sync::Arc::new(
                    slot.pane.text(lines).lines().map(str::to_string).collect(),
                ),
            })
            .collect();
        (open, copies)
    }

    fn search_found(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        id: u64,
        source: Source,
        rows: Vec<Found>,
    ) {
        let Some(c) = ctx.client_mut(client) else {
            return;
        };
        // Either window may hold one.
        for l in c.overlays.every_mut() {
            if let Some(b) = l.overlay.as_mut().as_any_mut().downcast_mut::<SearchBox>()
                && b.asks(id)
            {
                if b.answered(id, source, rows) {
                    c.dirty = true;
                }
                return;
            }
        }
    }

    /// A hook from a pane's Claude: a prompt's links are kept for the link
    /// commands (src/views/given.rs), since Claude Code shows pasted text
    /// as "[Pasted text #1]", and a finished turn's are timed, so the
    /// commands list the newest first; a fresh session starts with none.
    pub fn links_hook(&mut self, pane: PaneId, hook: &crate::agent::Hook, payload: &Value) {
        if !hook.agent.is_empty() {
            return;
        }
        let text = |key: &str| payload.get(key).and_then(Value::as_str);
        match hook.event.as_str() {
            "SessionStart" if hook.source != "compact" => self.given.forget(pane),
            "UserPromptSubmit" => {
                if let Some(prompt) = text("prompt") {
                    self.given.took(pane, prompt, util::now_ms());
                }
            }
            "Stop" => {
                if let Some(reply) = text("last_assistant_message") {
                    self.given.replied(pane, reply, util::now_ms());
                }
            }
            _ => {}
        }
    }

    /// Whether a pane is the notes app's (`@notes_pane`).
    fn is_notes_pane(ctx: &dyn Ctx, pane: PaneId) -> bool {
        ctx.pane(pane).is_some_and(|slot| {
            slot.opts
                .get("@notes_pane")
                .is_some_and(|v| !v.is_empty() && v != "0")
        })
    }

    /// The tab's panes other than `pane` and the notes pane.
    fn other_panes(&self, ctx: &dyn Ctx, pane: PaneId, tab: TabId) -> Vec<PaneId> {
        ctx.tab_panes(tab)
            .into_iter()
            .filter(|p| *p != pane && !Self::is_notes_pane(ctx, *p))
            .collect()
    }

    /// The note open in a pane's tab: its name, its text and its folder
    /// (which a picture pasted into it is named from), when a pane of
    /// that tab is the notes pane and the notes app shows a note; nothing
    /// from a note closed or open in another tab.
    fn tab_note_text(&self, ctx: &dyn Ctx, pane: PaneId) -> Option<(String, String, PathBuf)> {
        let tab = ctx.pane(pane)?.tab;
        let notes = ctx
            .tab_panes(tab)
            .into_iter()
            .find(|p| Self::is_notes_pane(ctx, *p))?;
        let rel = ctx.shown_in(notes)?;
        let file = crate::notes::store::notes_dir().join(&rel);
        let text = util::read_text(&file)?;
        let folder = file.parent()?.to_path_buf();
        Some((rel.trim_end_matches(".md").to_string(), text, folder))
    }

    /// A pane's own links: its screen's and its scrollback's, newest
    /// first, then those in what you sent its Claude that it doesn't show.
    fn screen_links(&self, ctx: &dyn Ctx, pane: PaneId) -> Vec<Shown> {
        let Some(slot) = ctx.pane(pane) else {
            return Vec::new();
        };
        let (text, hyperlinks) = slot.pane.text_and_links(3000);
        let mut found = shown::links_in(&text, &hyperlinks);
        for given in self.given.of(pane) {
            if !found.iter().any(|s| s.url == given.url) {
                found.push(given);
            }
        }
        found
    }

    /// The links a pane shows, newest first (src/views/seen.rs), by when
    /// the pane's Claude (or, from the notes pane, the tab's other panes')
    /// last saw each and when the note open in the tab first held it; the
    /// untimed after them, in the order `listed_links` gives.
    fn pane_links(&mut self, ctx: &mut dyn Ctx, pane: PaneId) -> Result<Vec<Shown>, String> {
        let note = self.tab_note_text(ctx, pane);
        if let Some((name, text, _)) = &note {
            let file = crate::notes::store::notes_dir().join(format!("{name}.md"));
            let saved = std::fs::metadata(&file)
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map_or(i64::MAX, |d| d.as_millis() as i64)
                .min(util::now_ms());
            self.seen.note(name, &shown::note_links(text), saved);
        }
        let found = self.listed_links(ctx, pane, &note)?;
        // The panes whose links the list holds: the notes pane lists the
        // tab's others, any other pane its own alone.
        let mut claudes = vec![pane];
        if Self::is_notes_pane(ctx, pane)
            && note.is_some()
            && let Some(slot) = ctx.pane(pane)
        {
            claudes.extend(self.other_panes(ctx, pane, slot.tab));
        }
        let at = |url: &str| {
            let in_note = note
                .as_ref()
                .and_then(|(name, _, _)| self.seen.at(name, url));
            claudes
                .iter()
                .filter_map(|p| self.given.at(*p, url))
                .chain(in_note)
                .max()
        };
        Ok(seen::newest_first(found, at))
    }

    /// The links a pane shows: in the notes pane while it shows a note,
    /// the note's, top to bottom, then the tab's other panes'; in any
    /// other pane its own (`screen_links`), then those of the note open
    /// in its tab, marked as the note's. Each once, and why there are none,
    /// when there are none.
    fn listed_links(
        &self,
        ctx: &dyn Ctx,
        pane: PaneId,
        note: &Option<(String, String, PathBuf)>,
    ) -> Result<Vec<Shown>, String> {
        let Some(slot) = ctx.pane(pane) else {
            return Err("No pane here".into());
        };
        let mut found = Vec::new();
        let add = |found: &mut Vec<Shown>, more: Vec<Shown>| {
            for link in more {
                if !found.iter().any(|s: &Shown| s.url == link.url) {
                    found.push(link);
                }
            }
        };
        if Self::is_notes_pane(ctx, pane)
            && let Some((name, text, _)) = &note
        {
            add(&mut found, shown::note_links(text));
            for other in self.other_panes(ctx, pane, slot.tab) {
                add(&mut found, self.screen_links(ctx, other));
            }
            if found.is_empty() {
                return Err(format!("No links in {name} or this tab"));
            }
            return Ok(found);
        }
        add(&mut found, self.screen_links(ctx, pane));
        if let Some((_, text, _)) = &note {
            let marked = shown::note_links(text)
                .into_iter()
                .map(|link| Shown {
                    text: if link.text.is_empty() {
                        IN_THE_NOTE.into()
                    } else {
                        format!("{} · {IN_THE_NOTE}", link.text)
                    },
                    url: link.url,
                })
                .collect();
            add(&mut found, marked);
        }
        if found.is_empty() {
            return Err(if note.is_some() {
                "No links in this pane or its note".into()
            } else {
                "No links in this pane".into()
            });
        }
        Ok(found)
    }

    /// The mission control view in front of `client`, when one after the
    /// tabs is: what it shows as text (`mission::view_text`), its chosen
    /// row's Slack thread after the row, and its rows in that order. With
    /// mission control closed, the client's own view of a PR or a ticket.
    fn in_front(ctx: &mut dyn Ctx, client: ClientId) -> Option<InFront> {
        let (view, chosen) = match ctx.clients().get(&client)?.overlays.mission() {
            Some(m) => (
                m.current()?.clone(),
                m.chosen_item().map(|_| m.cursor as usize),
            ),
            None => match ctx.own_view_shown(client) {
                Some(shown) => shown,
                None => return Self::app_view_in_front(ctx, client),
            },
        };
        let beside = chosen
            .and_then(|at| view.data.items.get(at))
            .filter(|_| view.id == crate::day::slack_view::ID)
            .map(|item| ctx.part::<crate::day::Day>().slack_thread_texts(item))
            .unwrap_or_default();
        let mut rows: Vec<Item> = view.data.items.clone();
        if let Some(at) = chosen {
            let first = rows.remove(at);
            rows.sort_by_key(|item| std::cmp::Reverse(item.time));
            rows.insert(0, first);
        } else {
            rows.sort_by_key(|item| std::cmp::Reverse(item.time));
        }
        Some(InFront {
            title: view.title.clone(),
            slack: view.id == crate::day::slack_view::ID,
            texts: view.texts(chosen, beside),
            rows,
        })
    }

    /// The links in front of `client`: the mission control view's when one
    /// is in front, else the pane's (`pane_links`).
    fn links_in_front(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        pane: PaneId,
    ) -> Result<Vec<Shown>, String> {
        match Self::in_front(ctx, client) {
            Some(front) => {
                let found = crate::mission::view_text::links_of(&front.texts);
                if found.is_empty() {
                    return Err(format!("No links in the {} view", front.title));
                }
                Ok(found)
            }
            None => self.pane_links(ctx, pane),
        }
    }

    /// Whether mission control shows `client` a view after the tabs.
    pub(crate) fn shown_in_mission(ctx: &dyn Ctx, client: ClientId) -> bool {
        let own = ctx.own_view_in_front(client);
        own.is_some_and(|view| view != crate::mission::grid::TABS)
            || (ctx.clients().get(&client))
                .and_then(|c| c.overlays.mission())
                .is_some_and(|m| m.current().is_some())
    }

    /// A box about the tab in front (`about_tab`), unless mission control
    /// shows a view, where it opens in the middle, about the view.
    fn about_here(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        tab: TabId,
        open: impl FnOnce(&mut dyn Ctx),
    ) {
        if Self::shown_in_mission(ctx, client) {
            open(ctx);
        } else {
            ctx.about_tab(client, tab, open);
        }
    }

    /// A link to read beside the pane: one typed, or one of those the pane
    /// shows (link-view.sh's `pick`); Ctrl-O opens it in the browser.
    fn ask_link(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let Some((pane, tab, _)) = Self::here(ctx, client) else {
            return;
        };
        let shown = self.links_in_front(ctx, client, pane).unwrap_or_default();
        let picker = Picker::new("Read a link beside this pane", rows(&shown))
            .named("links")
            .prompt("Read: ")
            .exact()
            .free()
            .also("read it beside", "open in browser");
        self.about_here(ctx, client, tab, move |s| {
            s.pick_also(client, picker, move |server, client, picked| {
                let Some((picked, other)) = picked else {
                    return;
                };
                server.with(|this: &mut crate::views::Views, ctx| {
                    this.link_picked(ctx, client, pane, picked.value.trim(), other)
                });
            })
        });
    }

    /// M-p's "Open a link from this pane in the browser" (`copy` false) and
    /// "Copy a link from this pane" (`copy`), each list's Ctrl-O doing what
    /// link-view.sh's did: reading it beside the pane, and opening it.
    fn pick_link(&mut self, ctx: &mut dyn Ctx, client: ClientId, copy: bool) {
        let Some((pane, tab, _)) = Self::here(ctx, client) else {
            return;
        };
        let shown = match self.links_in_front(ctx, client, pane) {
            Ok(found) => found,
            Err(why) => return ctx.say(Some(client), &why),
        };
        let (title, prompt, enter, other) = if copy {
            ("Copy a link", "Copy: ", "copy it", "open in browser")
        } else {
            ("Open a link", "Open: ", "open in browser", "read it beside")
        };
        let picker = Picker::new(title, rows(&shown))
            .named("links")
            .prompt(prompt)
            .exact()
            .also(enter, other);
        self.about_here(ctx, client, tab, move |s| {
            s.pick_also(client, picker, move |server, client, picked| {
                let Some((picked, other)) = picked else {
                    return;
                };
                let url = picked.value;
                match (copy, other) {
                    (true, false) => {
                        server.to_clipboard(Some(client), &url);
                        server.say(Some(client), &format!("Copied {url}"));
                    }
                    (true, true) => server.with(|this: &mut crate::views::Views, ctx| {
                        this.link_picked(ctx, client, pane, &url, true)
                    }),
                    (false, other) => server.with(|this: &mut crate::views::Views, ctx| {
                        this.link_picked(ctx, client, pane, &url, !other)
                    }),
                }
            })
        });
    }

    /// The open tabs a pane's text names by number, newest first, each
    /// once, its own tab left out: the pane's screen and scrollback, then
    /// the note open in its tab; in the notes pane, the note first, then
    /// the tab's other panes'.
    fn mentioned_tabs(&self, ctx: &dyn Ctx, pane: PaneId) -> Vec<TabId> {
        let Some(slot) = ctx.pane(pane) else {
            return Vec::new();
        };
        let note = self.tab_note_text(ctx, pane).map(|(_, text, _)| text);
        let mut texts: Vec<String> = Vec::new();
        if Self::is_notes_pane(ctx, pane)
            && let Some(note) = note
        {
            texts.push(note);
            for other in self.other_panes(ctx, pane, slot.tab) {
                if let Some(s) = ctx.pane(other) {
                    texts.push(s.pane.text_and_links(3000).0);
                }
            }
        } else {
            texts.push(slot.pane.text_and_links(3000).0);
            texts.extend(note);
        }
        Self::tabs_named(ctx, &texts, Some(slot.tab))
    }

    /// The open tabs `texts` name by number, in their order, each once,
    /// `leave_out` left out.
    fn tabs_named(ctx: &dyn Ctx, texts: &[String], leave_out: Option<TabId>) -> Vec<TabId> {
        let mut tabs: Vec<TabId> = Vec::new();
        for text in texts {
            for tab in shown::tabs_in(text)
                .into_iter()
                .filter_map(|n| ctx.tab_numbered(n))
            {
                if Some(tab) != leave_out && !tabs.contains(&tab) {
                    tabs.push(tab);
                }
            }
        }
        tabs
    }

    /// M-p's "Go to a tab this pane mentions" (`copy` false) and "Copy the
    /// number of a tab this pane mentions" (`copy`), each list's Ctrl-O
    /// doing the other; with one tab named, going there needs no list.
    fn pick_mentioned_tab(&mut self, ctx: &mut dyn Ctx, client: ClientId, copy: bool) {
        let Some((pane, tab, _)) = Self::here(ctx, client) else {
            return;
        };
        let (tabs, none) = match Self::in_front(ctx, client) {
            Some(front) => {
                let texts: Vec<String> = front.texts.into_iter().map(|t| t.text).collect();
                let none = format!("No tabs named in the {} view", front.title);
                (Self::tabs_named(ctx, &texts, None), none)
            }
            None => (
                self.mentioned_tabs(ctx, pane),
                "No tabs named in this pane".into(),
            ),
        };
        if tabs.is_empty() {
            return ctx.say(Some(client), &none);
        }
        if let [tab] = tabs[..]
            && !copy
        {
            let n = ctx.tab_number(tab);
            if ctx.mission_in_front(client) || ctx.own_view_in_front(client).is_some() {
                ctx.mission_close(client);
            }
            ctx.go_to_tab(client, tab);
            let label = ctx.tab_label(tab);
            return ctx.say(Some(client), &format!("Went to tab {n} {label}"));
        }
        let items: Vec<PickItem> = tabs
            .iter()
            .map(|t| PickItem {
                off: false,
                text: format!("{} {}", ctx.tab_number(*t), ctx.tab_label(*t)),
                tags: ctx.tab_agent(*t).map(|a| a.name()).unwrap_or("").into(),
                key: String::new(),
                // The tab itself, since a number freed while the list is
                // open is given to the next tab opened.
                value: t.to_string(),
            })
            .collect();
        let (title, prompt, enter, other) = if copy {
            (
                "Copy a tab's number",
                "Copy: ",
                "copy its number",
                "go to it",
            )
        } else {
            ("Go to a tab", "Go to: ", "go to it", "copy its number")
        };
        let picker = Picker::new(title, items)
            .named("mentioned-tabs")
            .prompt(prompt)
            .also(enter, other);
        self.about_here(ctx, client, tab, move |s| {
            s.pick_also(client, picker, move |server, client, picked| {
                let Some((picked, other)) = picked else {
                    return;
                };
                let Some(tab) = picked
                    .value
                    .parse::<TabId>()
                    .ok()
                    .filter(|t| server.tabs().contains_key(t))
                else {
                    return server.say(Some(client), "That tab has closed");
                };
                if copy != other {
                    let n = server.tab_number(tab).to_string();
                    server.to_clipboard(Some(client), &n);
                    server.say(Some(client), &format!("Copied tab {n}"));
                } else {
                    if server.mission_in_front(client) || server.own_view_in_front(client).is_some()
                    {
                        server.mission_close(client);
                    }
                    server.go_to_tab(client, tab);
                }
            })
        });
    }

    /// A link picked from a list: opened in the browser (`browser`), else
    /// read beside the pane it was listed from.
    fn link_picked(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        pane: PaneId,
        url: &str,
        browser: bool,
    ) {
        if url.is_empty() {
            return;
        }
        if browser {
            if shown::safe(url) && links::host_of(url).is_some() {
                self.open_link(ctx, client, url.to_string());
            } else {
                ctx.say(Some(client), "That isn't a link that can be opened here");
            }
            return;
        }
        if !is_readable(url) {
            ctx.say(Some(client), "That isn't a link that can be read here");
            return;
        }
        // Read beside the tab's pane, which mission control would cover.
        if ctx.mission_in_front(client) || ctx.own_view_in_front(client).is_some() {
            ctx.mission_close(client);
        }
        let pane = Some(pane)
            .filter(|p| ctx.panes().contains_key(p))
            .or_else(|| ctx.current_pane(client));
        if let Some(pane) = pane {
            self.read_beside(ctx, pane, url);
        }
    }

    /// M-p's "Open an image or video from this pane": a file it names
    /// (from where the pane is, else `~` or absolute) or a link to one,
    /// newest first; Enter opens a file in its app and a link in the
    /// browser, Ctrl-O shows a file in its folder (link-view.sh's `media`).
    /// After them, those the last turns of the tab's Claude named that the
    /// screen doesn't show, marked as the conversation's, from its
    /// transcript as the sidebar last found it, read off the server's task.
    fn open_media(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let Some((pane, tab, dir)) = Self::here(ctx, client) else {
            return;
        };
        if let Some(front) = Self::in_front(ctx, client) {
            return self.media(ctx, client, tab, pane, front);
        }
        let links = self.pane_links(ctx, pane).unwrap_or_default();
        let Some(slot) = ctx.pane(pane) else {
            return;
        };
        let home = paths::home();
        let note = self.tab_note_text(ctx, pane);
        // Where the files are named, each with the folder a relative path
        // starts from: the pane, then the note open in its tab; from the
        // notes pane, the note's Markdown, then the tab's other panes.
        let mut sources = Vec::new();
        match &note {
            Some((_, note, folder)) if Self::is_notes_pane(ctx, pane) => {
                sources.push((note.clone(), folder.clone()));
                for other in self.other_panes(ctx, pane, slot.tab) {
                    if let Some(s) = ctx.pane(other) {
                        let dir = ctx.pane_own_dir(other).unwrap_or_else(paths::home);
                        sources.push((s.pane.text(3000), dir));
                    }
                }
            }
            Some((_, note, folder)) => {
                sources.push((slot.pane.text(3000), dir));
                sources.push((note.clone(), folder.clone()));
            }
            None => sources.push((slot.pane.text(3000), dir)),
        }
        let mut found: Vec<Shown> = Vec::new();
        for (text, dir) in &sources {
            for file in shown::media_in(text, dir, &home, &[]) {
                if !found.iter().any(|s| s.url == file.url) {
                    found.push(file);
                }
            }
        }
        found.extend(links.into_iter().filter(|l| shown::is_media(&l.url)));
        let none = if note.is_some() {
            "No image or video in this pane or its note"
        } else {
            "No image or video in this pane"
        };
        // The tab's Claude pane, whose directory its relative paths are from.
        let claude = ctx
            .panes_with_parked(tab)
            .into_iter()
            .find(|p| ctx.runs_claude(*p));
        let transcript = claude
            .and_then(|p| ctx.sidebar_row(p))
            .and_then(|read| read.transcript.clone());
        let (Some(claude), Some(file)) = (claude, transcript) else {
            return self.pick_media(ctx, client, tab, pane, found, none, Vec::new());
        };
        let dir = ctx.pane_own_dir(claude).unwrap_or_else(paths::home);
        ctx.off_task(
            client,
            move || {
                let words = crate::sidebar::claude::last_words(&file).unwrap_or_default();
                shown::media_in(&words, &dir, &home, &[])
            },
            move |server, client, said| {
                let mut found = found;
                for file in said {
                    if !found.iter().any(|s| s.url == file.url) {
                        found.push(Shown {
                            text: CONVERSATION.into(),
                            url: file.url,
                        });
                    }
                }
                server.with(|this: &mut crate::views::Views, ctx| {
                    this.pick_media(ctx, client, tab, pane, found, none, Vec::new())
                });
            },
        );
    }

    /// "Open an image or video" over the mission control view in front:
    /// the links to one in what it shows, then, on the Slack view, the
    /// pictures and videos of its rows' threads kept on this computer, the
    /// chosen row's first, each shown with Quick Look alone, as the view's
    /// own play shows them, since a message's sender chose its file.
    fn media(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        tab: TabId,
        pane: PaneId,
        front: InFront,
    ) {
        let mut found: Vec<Shown> = crate::mission::view_text::links_of(&front.texts)
            .into_iter()
            .filter(|l| shown::is_media(&l.url))
            .collect();
        let mut quick_look = Vec::new();
        if front.slack && settings::is_on(Key::SLACK_THREADS) {
            for item in &front.rows {
                // Its thread's place, since the files are any of its
                // messages', not only the row's sender's.
                let place = item.data.get("where").and_then(Value::as_str).unwrap_or("");
                let from = crate::mission::view_text::slack_from(place, "");
                for (_, name, file, _) in ctx.part::<crate::day::Day>().slack_playable(item, None).0
                {
                    let url = file.display().to_string();
                    if found.iter().any(|s| s.url == url) {
                        continue;
                    }
                    let name: String = name.chars().filter(|c| !c.is_control()).collect();
                    found.push(Shown {
                        text: format!("{} · {from}", crate::ui::draw::cut(&name, 40)),
                        url: url.clone(),
                    });
                    quick_look.push(url);
                }
            }
        }
        let none = format!("No image or video in the {} view", front.title);
        self.pick_media(ctx, client, tab, pane, found, &none, quick_look);
    }

    /// The media picker over what `open_media` found, or why it found
    /// nothing (`none`); the files in `quick_look` are shown with Quick
    /// Look rather than opened in their app.
    #[allow(clippy::too_many_arguments)]
    fn pick_media(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        tab: TabId,
        pane: PaneId,
        found: Vec<Shown>,
        none: &str,
        quick_look: Vec<String>,
    ) {
        if found.is_empty() {
            return ctx.say(Some(client), none);
        }
        let picker = Picker::new("Images and videos", rows(&found))
            .named("media")
            .prompt("Open: ")
            .exact()
            .also("open it", "show in its folder");
        self.about_here(ctx, client, tab, move |s| {
            s.pick_also(client, picker, move |server, client, picked| {
                let Some((picked, folder)) = picked else {
                    return;
                };
                let target = picked.value;
                if target.contains("://") {
                    return server.with(|this: &mut crate::views::Views, ctx| {
                        this.link_picked(ctx, client, pane, &target, true)
                    });
                }
                let file = PathBuf::from(&target);
                if !file.is_file() {
                    return server.say(Some(client), &format!("{} is gone", paths::tilde(&file)));
                }
                let tx = server.answers(client);
                tokio::task::spawn_blocking(move || {
                    let opened = if folder {
                        crate::platform::reveal(&file)
                    } else if quick_look.contains(&target) {
                        crate::mux::native::preview::show(&file, tx.queue())
                    } else {
                        crate::platform::open(&target)
                    };
                    if let Err(e) = opened {
                        Self::say_later(&tx, client, format!("Couldn't open it: {e:#}"));
                    }
                });
            })
        });
    }

    /// The link read beside this pane, in the browser.
    fn open_link_read(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let Some((_, tab, _)) = Self::here(ctx, client) else {
            return;
        };
        let url = self
            .marked_in(ctx, tab, LINK_VIEW)
            .and_then(|p| ctx.pane(p))
            .and_then(|s| s.opts.get(LINK_URL).cloned())
            .filter(|u| links::host_of(u).is_some());
        match url {
            Some(url) => self.open_link(ctx, client, url),
            None => ctx.say(Some(client), "No link is being read in this tab"),
        }
    }

    /// The Slack message handed to the tab last (`@tab_slack`), in the
    /// browser.
    fn open_slack_message(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        let Some((_, tab, _)) = Self::here(ctx, client) else {
            return;
        };
        let url = ctx
            .tab_opt(tab, crate::mission::choices::TAB_SLACK)
            .filter(|u| links::host_of(u).is_some());
        match url {
            Some(url) => self.open_link(ctx, client, url),
            None => ctx.say(Some(client), "No Slack message for this tab"),
        }
    }
}

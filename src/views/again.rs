//! M-p's "Read this view again": the view in front, else the one view
//! beside it in the tab, asked on its socket (`follow`) to read what its
//! service sends now, as `r` asks it: `reread` alone, which the view says
//! as it reads and, when the read fails, why, the copy shown staying until
//! the new one is read.
//!
//! A pane counts while it has `@view_follows` (`VIEW_FOLLOWS`), which the
//! server sets as it opens a view that follows (the PR and ticket views,
//! the link reader on a web page, a GitHub PR or a Linear issue, the checks
//! view, mission control's CI log and the PR or ticket as pictures), and
//! which goes with the program (`respawn::PROGRAM_MARKS`), so nothing asks
//! the view whether it is one. The palette lists the command only while
//! there is exactly one such view to act on and its service is on, read
//! from the panes' marks alone, so it never guesses between two and
//! nothing on the palette's path waits.

use super::Views;
use super::follow;
use super::image::{PR_TOOL, TICKET_TOOL};
use super::page;
use super::serve::{
    CHECKS_VIEW, InFront, LINK_URL, LINK_VIEW, PR_VIEW, TICKET_ID, TICKET_VIEW, VIEW_FOLLOWS,
};
use crate::diff::in_place::IN_PLACE;
use crate::mux::PaneId;
use crate::mux::frontends::Frontends;
use crate::mux::native::wire::Viewed;
use crate::mux::part::{Ctx, CtxExt};
use crate::mux::server::ClientId;
use crate::settings::{self, Key};
use crate::tickets::Ticket;

/// What a view offers its reading again as.
const READ_AGAIN: &str = "read-again";

/// Mission control's CI log read beside the pane (src/mission/serve.rs).
pub const CI_LOG: &str = "@ci_log";

/// The service a following view reads, by its marks: GitHub for the PR
/// view, the checks view, the CI log, a PR link and the PR's pictures (and
/// a ticket view on a GitHub issue), Linear for a Linear ticket, project or
/// issue link and the ticket's pictures; none for a web page.
fn service(opts: &std::collections::BTreeMap<String, String>) -> Option<Key> {
    let marked = |mark: &str| opts.get(mark).is_some_and(|v| v == "1");
    let tool = |name: &str| opts.get(IN_PLACE).is_some_and(|t| t == name);
    if marked(TICKET_VIEW) {
        return opts
            .get(TICKET_ID)
            .and_then(|arg| crate::tickets::Ticket::parse(arg))
            .map(|ticket| ticket.source().setting());
    }
    if marked(PR_VIEW) || marked(CHECKS_VIEW) || marked(CI_LOG) || tool(PR_TOOL) {
        return Some(Key::GITHUB);
    }
    if tool(TICKET_TOOL) {
        return Some(Key::LINEAR);
    }
    let link = marked(LINK_VIEW)
        .then(|| opts.get(LINK_URL))
        .flatten()
        .and_then(|url| page::kind_of(url, std::path::Path::new("")).ok());
    match link {
        Some(page::Kind::Pr { .. }) => Some(Key::GITHUB),
        Some(page::Kind::Ticket(_)) => Some(Key::LINEAR),
        _ => None,
    }
}

/// Whether the pane with these options is a view that follows: marked so,
/// or a PR or ticket view a build before the mark opened (kept over an
/// upgrade or a restore), which has always listened on its socket.
fn follows(opts: &std::collections::BTreeMap<String, String>) -> bool {
    [VIEW_FOLLOWS, PR_VIEW, TICKET_VIEW]
        .iter()
        .any(|mark| opts.get(*mark).is_some_and(|v| v == "1"))
}

/// A service's name, as a box says it is off.
fn named(service: Key) -> &'static str {
    if service == Key::LINEAR {
        "Linear"
    } else {
        "GitHub"
    }
}

/// A view's own command split into the view it is of and what the view
/// offers it as (`pr-view-read-again` is `pr-view`'s `read-again`).
pub fn in_front_command(name: &str) -> Option<(&'static str, &str)> {
    super::IN_FRONT.iter().find_map(|(app, _)| {
        let offer = name.strip_prefix(app)?.strip_prefix('-')?;
        (!offer.is_empty()).then_some((*app, offer))
    })
}

impl Views {
    /// The view "Read this view again" acts on for `client`: the focused
    /// pane when it is one, else the one such view in its tab, never one
    /// of two, with the service it reads.
    fn again_view(ctx: &dyn Ctx, client: ClientId) -> Option<(PaneId, Option<Key>)> {
        let here = ctx.current_pane(client)?;
        let slot = ctx.pane(here)?;
        let view = if follows(&slot.opts) {
            here
        } else {
            let views: Vec<PaneId> = ctx
                .tab(slot.tab)?
                .layout
                .panes()
                .into_iter()
                .filter(|p| ctx.pane(*p).is_some_and(|s| follows(&s.opts)))
                .collect();
            // Two or more, whatever their services, are none: a key
            // pressed says a lone one's service is off.
            match views.as_slice() {
                [one] => *one,
                _ => return None,
            }
        };
        Some((view, service(&ctx.pane(view)?.opts)))
    }

    /// The ticket the client's own view shows, which no pane says it does,
    /// while its service is on, and whether that view has the keys.
    pub(super) fn ticket_of_the_app(ctx: &dyn Ctx, client: ClientId) -> (Option<Ticket>, bool) {
        let Some((Viewed::Ticket(id), has_keys)) = ctx.app_view_shown(client) else {
            return (None, false);
        };
        let ticket = Ticket::parse(id).filter(|t| t.source().is_on());
        (ticket, has_keys)
    }

    /// The PR or ticket in the client's own view while that has the keys, as
    /// `in_front` gives a mission control view: the pane is under it.
    pub(super) fn app_view_in_front(ctx: &dyn Ctx, client: ClientId) -> Option<InFront> {
        let (shown, _) = ctx.app_view_shown(client).filter(|(_, keys)| *keys)?;
        let (title, id) = match shown {
            Viewed::Pr { pr, .. } => ("PR", pr),
            Viewed::Ticket(ticket) => ("ticket", ticket),
        };
        Some(InFront {
            title: title.into(),
            slack: false,
            texts: ctx.part::<Frontends>().texts_of(id).to_vec(),
            rows: Vec::new(),
        })
    }

    /// Whether it is the view the client draws itself that is acted on: one
    /// with the keys, or in front of a focused pane that is no such view.
    fn is_the_apps(ctx: &dyn Ctx, client: ClientId) -> bool {
        let here = ctx.current_pane(client).and_then(|p| ctx.pane(p));
        let in_pane = here.is_some_and(|slot| follows(&slot.opts));
        ctx.app_view_shown(client)
            .is_some_and(|(_, has_keys)| has_keys || !in_pane)
    }

    /// Whether the palette lists "Read this view again" for `client`: a
    /// view to act on, whose service Settings has on.
    pub(crate) fn again_listed(ctx: &dyn Ctx, client: ClientId) -> bool {
        if Self::is_the_apps(ctx, client) {
            // A ticket's service is said, off, as it is refused.
            let is_pr = ctx
                .app_view_shown(client)
                .is_some_and(|(v, _)| v.view() == super::commands::PR_VIEW);
            return !is_pr || settings::is_on(Key::GITHUB);
        }
        Self::again_view(ctx, client)
            .is_some_and(|(_, service)| service.is_none_or(settings::is_on))
    }

    /// The PR view or ticket view in front of `client`, with what it is
    /// (`super::IN_FRONT`'s name, `pr-view`): the pane with the keys, never
    /// one beside it, whose own commands M-p lists first.
    pub(crate) fn view_in_front(ctx: &dyn Ctx, client: ClientId) -> Option<(PaneId, &'static str)> {
        let here = ctx.current_pane(client)?;
        Some((here, Self::view_of_pane(ctx, here)?))
    }

    /// The view with commands of its own a pane shows, by its name.
    pub(crate) fn view_of_pane(ctx: &dyn Ctx, pane: PaneId) -> Option<&'static str> {
        let opts = &ctx.pane(pane)?.opts;
        let marked = |mark: &str| opts.get(mark).is_some_and(|v| v == "1");
        if marked(PR_VIEW) {
            Some(super::commands::PR_VIEW)
        } else if marked(TICKET_VIEW) {
            Some(super::commands::TICKET_VIEW)
        } else {
            None
        }
    }

    /// One of a view's own commands (`pr-view-read-again`), picked in M-p
    /// or bound in keys.json: run in that view in front, on its socket, as
    /// its key or its menu would (`pager::Pager::run_offered`).
    pub(crate) fn run_in_front(&mut self, ctx: &mut dyn Ctx, client: ClientId, name: &str) {
        let Some((app, offer)) = in_front_command(name) else {
            return;
        };
        let words = super::IN_FRONT
            .iter()
            .find(|(a, _)| *a == app)
            .map_or("", |(_, w)| w);
        if ctx
            .app_view_shown(client)
            .is_some_and(|(v, keys)| keys && v.view() == app)
        {
            return self.run_in_app(ctx, client, offer);
        }
        let view = Self::view_in_front(ctx, client).filter(|(_, a)| *a == app);
        let Some((view, _)) = view else {
            ctx.say(Some(client), &format!("There's no {words} view in front."));
            return;
        };
        let socket = follow::socket_for(&view.to_string());
        let request = format!("{}{offer}", follow::RUN);
        ctx.off_task(
            client,
            move || crate::notes::socket::send(&socket, &request).map_err(|e| format!("{e:#}")),
            |ctx, client, sent| {
                if let Err(why) = sent {
                    ctx.say(Some(client), &format!("The view couldn't do it: {why}"));
                }
            },
        );
    }

    /// One of the commands of the view a native client draws itself: its own
    /// to do, or the server's beneath it, as its pane's menu runs them.
    fn run_in_app(&mut self, ctx: &mut dyn Ctx, client: ClientId, offer: &str) {
        use super::commands;
        let is = |command: &str| in_front_command(command).is_some_and(|(_, o)| o == offer);
        if is(commands::PR_VIEW_RESOLVE_CONFLICTS) {
            self.command(ctx, client, commands::RESOLVE_CONFLICTS);
        } else if is(commands::PR_VIEW_FAILING_CHECKS) {
            self.command(ctx, client, commands::FAILING_CHECKS);
        } else if is(commands::PR_VIEW_TAB_PRS) {
            ctx.act(client, crate::mux::keys::Action::TabPrs);
        } else {
            ctx.app_view_runs(client, offer);
        }
    }

    /// M-p's "Read this view again", the focus staying where it is.
    pub(crate) fn read_again(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        if Self::is_the_apps(ctx, client) {
            return ctx.app_view_runs(client, READ_AGAIN);
        }
        let Some((view, service)) = Self::again_view(ctx, client) else {
            ctx.say(Some(client), "There's no view here to read again.");
            return;
        };
        if let Some(off) = service.filter(|s| !settings::is_on(*s)) {
            let words = format!(
                "{} is off in Settings, so the view isn't read again.",
                named(off)
            );
            ctx.say(Some(client), &words);
            return;
        }
        let socket = follow::socket_for(&view.to_string());
        ctx.off_task(
            client,
            move || crate::notes::socket::send(&socket, follow::REREAD).is_ok(),
            |ctx, client, answered| {
                if !answered {
                    ctx.say(
                        Some(client),
                        "The view didn't answer, so it wasn't read again.",
                    );
                }
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    fn opts(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn each_view_reads_its_own_service() {
        assert_eq!(service(&opts(&[(PR_VIEW, "1")])), Some(Key::GITHUB));
        for mark in [CHECKS_VIEW, CI_LOG] {
            assert_eq!(service(&opts(&[(mark, "1")])), Some(Key::GITHUB), "{mark}");
        }
        assert_eq!(service(&opts(&[(IN_PLACE, PR_TOOL)])), Some(Key::GITHUB));
        assert_eq!(
            service(&opts(&[(IN_PLACE, TICKET_TOOL)])),
            Some(Key::LINEAR)
        );
        let ticket = |id: &str| opts(&[(TICKET_VIEW, "1"), (TICKET_ID, id)]);
        assert_eq!(service(&ticket("ABC-12")), Some(Key::LINEAR));
        assert_eq!(service(&ticket("acme/app#12")), Some(Key::GITHUB));
        let link = |url: &str| opts(&[(LINK_VIEW, "1"), (LINK_URL, url)]);
        assert_eq!(
            service(&link("https://github.com/o/r/pull/12")),
            Some(Key::GITHUB)
        );
        assert_eq!(
            service(&link("https://linear.app/x/issue/ABC-1/t")),
            Some(Key::LINEAR)
        );
        assert_eq!(service(&link("https://example.com/a")), None);
        assert_eq!(service(&link("https://github.com/o/r/issues/3")), None);
    }

    #[test]
    fn only_a_marked_pane_follows() {
        assert!(follows(&opts(&[(VIEW_FOLLOWS, "1")])));
        assert!(
            follows(&opts(&[(PR_VIEW, "1")])),
            "an older build's PR view"
        );
        assert!(!follows(&opts(&[(LINK_VIEW, "1")])));
    }
}

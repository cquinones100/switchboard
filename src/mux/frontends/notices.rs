//! The notifications, beyond what any view's items say: their sources, each
//! a heading folded for every frontend and with a menu of its own, and one
//! notification whole (`Wanted::Notice`), as the view it came from shows it.
//! A Slack message's is its thread, which is read as it is asked for, so a
//! frontend asks again while one is being read.

use switchboard_protocol as wire;
use switchboard_protocol::action::{Done, Offer, Outcome, Target};
use switchboard_protocol::server::Reply;
use switchboard_protocol::state as is;
use switchboard_protocol::whole::WholeNotice;

use super::limits::Audience;
use super::slack::ticket_of;
use crate::day::calendar::{self, CalEvent, Ref};
use crate::day::slack_thread::Said;
use crate::items::{Item, ViewData};
use crate::mission::notifications_view::{self, GroupAct};
use crate::mission::views::{self as mission_views, View};
use crate::mission::{choices, history, slack_board, slack_told};
use crate::mux::server::Server;
use crate::remote::options::GONE;
use crate::sidebar::notices;
use crate::sidebar::serve::Notices;
use crate::tickets::Ticket;
use crate::util;

pub(super) const FOLD: &str = "fold-source";
pub(super) const UNFOLD: &str = "unfold-source";
pub(super) const DISMISS_GROUP: &str = "dismiss-source";
pub(super) const DISMISS_SHOWN: &str = "dismiss-every-source";

/// The source whose heading `on` is, for a frontend that lists them.
pub(super) fn source_named(audience: Audience, on: &Target) -> Option<&str> {
    let Target::Item { view, item } = on else {
        return None;
    };
    let is_listed = audience == Audience::Full && view.0 == notifications_view::ID.key();
    item.0.strip_prefix(history::GROUP).filter(|_| is_listed)
}

fn name_of(act: &GroupAct) -> &'static str {
    match act {
        GroupAct::Fold(_, true) => FOLD,
        GroupAct::Fold(_, false) => UNFOLD,
        GroupAct::Dismiss(..) => DISMISS_GROUP,
        GroupAct::DismissShown => DISMISS_SHOWN,
    }
}

/// Whether what an event names is a pull request (`web#41`), not a ticket.
fn is_pr(named: &Ref) -> bool {
    named.id.contains('#')
}

/// When a meeting is, its call and the pull requests it names.
fn meeting_words(event: &CalEvent, tz: &jiff::tz::TimeZone) -> String {
    let when = event.starts(tz).zip(event.ends(tz));
    let when = when.map(|(from, to)| calendar::range(from, to, tz));
    let prs = event.refs.iter().filter(|r| is_pr(r));
    let prs = prs.map(|r| r.url.clone().unwrap_or_else(|| r.id.clone()));
    let words = when.into_iter().chain(event.join.clone()).chain(prs);
    words.collect::<Vec<_>>().join("\n")
}

/// The Slack view's row for a message: its thread's, with every message of
/// it the looks brought, unless the view no longer lists it. `slack` is as
/// `views_for` gives it, its messages by thread already.
fn row_of(slack: Option<&View>, message: &str) -> Option<Item> {
    let mut rows = slack?.data.items.iter();
    rows.find(|row| holds(row, message)).cloned()
}

/// Whether a view's item is the one with this id, or a thread's row over it.
fn holds(item: &Item, id: &str) -> bool {
    item.id == id || slack_board::members(item).iter().any(|m| m.id == id)
}

impl Server {
    fn source_is_folded(&self, source: &str) -> bool {
        let state = self.part::<crate::mission::MissionState>();
        state.notice_folded.contains(source)
    }

    /// The notifications as a frontend on the computer is sent them: which
    /// sources are folded, and how many came this week.
    pub(super) fn notices_as_listed(&self, view: &mut is::View) {
        for group in &mut view.groups {
            group.item = Some(wire::ItemId(format!("{}{}", history::GROUP, group.title)));
            group.is_folded = self.source_is_folded(&group.title);
        }
        if view.groups.is_empty() {
            return;
        }
        let mut words = vec![format!("{} new", view.needs_you)];
        if Self::notice_history_on() {
            let kept = self.part::<Notices>().kept();
            let kept: Vec<_> = kept.iter().map(|e| &**e).collect();
            let zone = jiff::tz::TimeZone::system();
            let counts = history::counts(&kept, util::local_now().date(), &zone);
            words.push(format!("{} this week", counts.week));
        }
        view.line = words.join(" · ");
    }

    /// What a source's heading's menu offers: run by the macOS app's client,
    /// which asks what it asks, so nothing without one, nor over a filter,
    /// which hides some of what it would act on.
    fn source_choices(&self, source: &str) -> Vec<(String, GroupAct)> {
        let app = self.draws_own_views();
        let is_whole = app.is_some_and(|app| {
            let view = View {
                id: notifications_view::ID,
                title: String::new(),
                data: Default::default(),
                loaded: true,
            };
            !self.is_filtered(app, &view)
        });
        if !is_whole {
            return Vec::new();
        }
        self.notice_group_choices(source, self.source_is_folded(source))
    }

    pub(super) fn source_offers(&self, source: &str) -> Vec<Offer> {
        let choices = self.source_choices(source).into_iter();
        choices
            .map(|(words, act)| Offer {
                action: name_of(&act).into(),
                words,
                allowed: true,
                why_not: None,
                asks: false,
                choices: Default::default(),
            })
            .collect()
    }

    pub(super) fn source_option_run(
        &mut self,
        source: &str,
        action: &str,
    ) -> Result<Outcome, String> {
        let choices = self.source_choices(source).into_iter();
        let mut acts = choices.map(|(_, act)| act);
        let act = acts.find(|act| name_of(act) == action).ok_or(GONE)?;
        let client = self.draws_own_views().ok_or(GONE)?;
        self.notice_group_act(client, act);
        self.frontends_changed();
        Ok(Outcome::Done(Done::default()))
    }

    /// A notification whole.
    pub(super) fn whole_notice(
        &mut self,
        audience: Audience,
        id: &wire::ItemId,
    ) -> Result<Option<Reply>, String> {
        if audience == Audience::Phone {
            return Err("The phone isn't sent that.".into());
        }
        let views = self.views_for(audience);
        let listed = |key: mission_views::ViewId| views.iter().find(|v| v.id == key);
        let all = listed(notifications_view::ID).ok_or(GONE)?;
        let mut items = all.data.items.iter();
        let item = items
            .find(|i| history::own_id(i) == id.0 && !mission_views::is_header(i))
            .ok_or(GONE)?;
        let goes_to = self.goes_to(audience);
        let offers = self.item_offers(&self.menu_facts(), audience, all, item, &goes_to);
        let (source, own_id) = choices::notice_of(item);
        // The view that lists it still, which the two weeks kept outlast.
        let its_id = notices::id_in_its_view(&source, &own_id);
        let lists_it = |id: &mission_views::ViewId| {
            let mut items = listed(*id).into_iter().flat_map(|v| &v.data.items);
            items.any(|i| holds(i, &its_id))
        };
        let view = notices::view_of(&source).filter(lists_it);
        let view = view.and_then(crate::mission::mission_view::of);
        let mut whole = WholeNotice {
            item: id.clone(),
            place: notifications_view::menu_title(item),
            view: view.map(|v| v.title().to_string()),
            text: String::new(),
            why: String::new(),
            thread: None,
            reading: false,
            tickets: Vec::new(),
            offers,
        };
        if source != "slack" {
            let tz = jiff::tz::TimeZone::system();
            let event = serde_json::from_value::<CalEvent>(item.data["event"].clone());
            let event = event.ok().filter(|_| source == "meeting");
            whole.text = match &event {
                Some(event) => meeting_words(event, &tz),
                None => notifications_view::notice_body(item).unwrap_or_default(),
            };
            // The ticket it is about, as the Inbox view shows it, or those a
            // meeting names.
            let refs: Vec<String> =
                match (event, item.data["ticket"].as_str().and_then(Ticket::parse)) {
                    (Some(event), _) => {
                        let tickets = event.refs.into_iter().filter(|r| !is_pr(r));
                        tickets.map(|r| r.id).collect()
                    }
                    (None, Some(Ticket::Linear(id))) => vec![id],
                    _ => Vec::new(),
                };
            if !refs.is_empty() {
                let about = Said {
                    refs,
                    ..Said::default()
                };
                let tabs = self.sidebar_all_tabs();
                let work = slack_told::work_of(&[&about], &views, &tabs, &tz, util::now_ms());
                whole.tickets = work.tickets.into_iter().map(ticket_of).collect();
            }
            return Ok(Some(Reply::Notice { notice: whole }));
        }
        let mut message = item.clone();
        message.id = own_id;
        let slack = listed(crate::day::slack_view::ID);
        let row = row_of(slack, &message.id).unwrap_or(message);
        let kind = row.data["kind"].as_str().unwrap_or_default().to_string();
        // With the Slack view off nothing is read from Slack, nor does
        // anything say what is new.
        let is_on = slack.is_some();
        let of_row = View {
            id: crate::day::slack_view::ID,
            title: String::new(),
            data: ViewData {
                head: slack.map_or_else(
                    || serde_json::json!({ "seen": i64::MAX }),
                    |v| v.data.head.clone(),
                ),
                items: vec![row.clone()],
                ..Default::default()
            },
            loaded: true,
        };
        let (thread, reading) = self.thread_told(&of_row, &row, is_on);
        if !thread.place.is_empty() {
            whole.place = thread.place.clone();
        }
        whole.why = slack_board::brought_by(&kind).into();
        whole.reading = reading;
        whole.thread = Some(thread);
        Ok(Some(Reply::Notice { notice: whole }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::slack_told::{Seen, Told};
    use serde_json::json;

    fn message(ts: &str, text: &str) -> Item {
        let mut item = Item::new(format!("C1:{ts}"), "Ada").data(json!({
            "where": "#web", "kind": "thread", "thread": "C1:100.0", "ts": ts, "from": "Ada",
            "message": { "channel": "C1", "ts": ts, "thread": "100.0" },
        }));
        item.lines = vec![text.into()];
        item
    }

    #[test]
    fn a_heading_is_an_item_of_the_notifications_only_and_never_the_phones() {
        let on = |view: &str, item: &str| Target::Item {
            view: wire::ViewId(view.into()),
            item: wire::ItemId(item.into()),
        };
        let slack = on("notifications", "group:Slack");
        assert_eq!(source_named(Audience::Full, &slack), Some("Slack"));
        assert_eq!(source_named(Audience::Phone, &slack), None);
        assert_eq!(source_named(Audience::Full, &on("prs", "group:x")), None);
        let row = on("notifications", "slack\tD1");
        assert_eq!(source_named(Audience::Full, &row), None);
    }

    #[test]
    fn a_message_is_found_in_its_threads_row_while_the_slack_view_lists_it() {
        let mut slack = View {
            id: crate::day::slack_view::ID,
            title: String::new(),
            data: crate::items::ViewData {
                items: vec![message("120.0", "ship it"), message("110.0", "ok")],
                ..Default::default()
            },
            loaded: true,
        };
        slack_board::in_order(&mut slack.data.items, true);
        let listed = row_of(Some(&slack), "C1:110.0").unwrap();
        let words = Told::of(&listed, None, &Seen::of(&slack.data, &listed)).messages;
        let words: Vec<_> = words.iter().map(|(m, _)| &*m.text).collect();
        assert_eq!(words, ["ok", "ship it"], "every message of its thread");
        assert!(row_of(Some(&slack), "C1:90.0").is_none());
        assert!(row_of(None, "C1:110.0").is_none());
    }

    #[test]
    fn a_meeting_says_when_it_is_and_where_its_call_is() {
        let event = CalEvent {
            title: "Sync".into(),
            start: Some("2026-01-05T10:00:00Z".into()),
            end: Some("2026-01-05T10:30:00Z".into()),
            join: Some("https://example.com/call".into()),
            refs: vec![
                Ref {
                    id: "ABC-121".into(),
                    url: None,
                },
                Ref {
                    id: "web#41".into(),
                    url: Some("https://example.com/web/pull/41".into()),
                },
            ],
            ..Default::default()
        };
        let words = meeting_words(&event, &jiff::tz::TimeZone::UTC);
        assert_eq!(
            words,
            "10 – 10:30 AM\nhttps://example.com/call\nhttps://example.com/web/pull/41"
        );
    }
}

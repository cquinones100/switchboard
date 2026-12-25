//! Mission control's Calendar view as the protocol gives it: every day the
//! calendar was read for, so a frontend moves between them by itself, each
//! event with what the terminal's pane beside the day says of it
//! (src/mission/calendar.rs). Built from what the server holds alone.

use std::collections::BTreeMap;

use jiff::Zoned;
use switchboard_protocol as wire;
use switchboard_protocol::calendar as held;
use switchboard_protocol::state as is;

use crate::day::Day;
use crate::day::calendar::{self, CalEvent, Feed};
use crate::items::{Item, ViewData};
use crate::mission::MissionState;
use crate::mission::calendar::{self as drawn, NoteLine};
use crate::mission::views::View;
use crate::mux::server::Server;
use crate::util;

/// The note items that name an event, by its item's id.
type Notes<'a> = &'a dyn Fn(&str) -> &'a [NoteLine];

fn reply_of(words: &str) -> held::EventReply {
    match words {
        "going" => held::EventReply::Going,
        "yours" => held::EventReply::Yours,
        "maybe" => held::EventReply::Maybe,
        "not going" | "declined" => held::EventReply::NotGoing,
        _ => held::EventReply::NotAnswered,
    }
}

fn work_of(e: &CalEvent, views: &[View], notes: &[NoteLine]) -> Vec<held::EventWork> {
    let named = e.refs.iter().map(|r| {
        let known = drawn::known_work(r, views);
        held::EventWork {
            id: Some(r.id.clone()),
            state: match &known {
                Some(work) if work.is_done => is::ItemState::Passed,
                Some(_) => is::ItemState::Working,
                None => is::ItemState::Idle,
            },
            title: known.as_ref().map_or(String::new(), |w| w.title.clone()),
            stands: known.map_or(String::new(), |w| w.state),
        }
    });
    let noted = notes.iter().map(|n| held::EventWork {
        id: None,
        title: n.item.clone(),
        stands: if n.needs_choice {
            "Needs a choice".into()
        } else {
            n.plan.clone().unwrap_or_else(|| n.note.clone())
        },
        state: if n.needs_choice {
            is::ItemState::NeedsYou
        } else {
            is::ItemState::Idle
        },
    });
    named.chain(noted).collect()
}

fn event_of(item: &Item, now: &Zoned, views: &[View], notes: Notes) -> Option<held::Event> {
    let e: CalEvent = serde_json::from_value(item.data.clone()).ok()?;
    let tz = now.time_zone();
    let moved_from = e.moved_from.as_deref();
    let moved_from = moved_from.and_then(|at| calendar::parse_instant(at, tz));
    // A day /today saved names the organizer alone.
    let is_marked = e.attendees.iter().any(|a| a.organizes);
    let attendees = e.attendees.iter().map(|a| held::Attendee {
        name: a.name.clone(),
        reply: reply_of(&a.reply),
        organizes: a.organizes || !is_marked && e.organizer.as_ref() == Some(&a.name),
        is_you: a.is_you,
    });
    Some(held::Event {
        item: wire::ItemId(item.id.clone()),
        title: e.title.clone(),
        detail: item.detail.clone(),
        all_day: e.all_day,
        starts: e.starts(tz).map(|t| t.as_millisecond()),
        ends: e.ends(tz).map(|t| t.as_millisecond()),
        moved_from: moved_from.map(|t| t.as_millisecond()),
        you: reply_of(&e.you),
        can_answer: !calendar::rsvp_choices(&e).is_empty(),
        call: e.join.as_ref().map(|link| held::Call {
            link: link.clone(),
            place: drawn::place(link),
        }),
        link: e.link.clone(),
        organizer: e.organizer.clone(),
        attendees: attendees.collect(),
        agenda: e.description.clone(),
        work: work_of(&e, views, notes(&item.id)),
    })
}

/// The view's days: today as the view has it, and the others from the feed.
/// None while the view has no calendar to show days of.
fn calendar_of(
    today: &ViewData,
    feed: &Feed,
    now: &Zoned,
    views: &[View],
    notes: Notes,
) -> Option<held::Calendar> {
    if today.setup.is_some() {
        return None;
    }
    let date = util::ymd(now);
    let others = feed.days.keys().filter(|day| **day != date);
    let mut days: BTreeMap<String, ViewData> = others
        .filter_map(|day| {
            let view = calendar::other_day_view(feed, day, now).ok()?;
            Some((day.clone(), view))
        })
        .collect();
    days.insert(date.clone(), today.clone());
    let days = days.into_iter().map(|(date, view)| held::CalendarDay {
        next: calendar::next_day(feed, &date, now.time_zone()).map(|next| held::NextDay {
            date: next.date,
            passes_weekend: next.skipped,
        }),
        wrong: view.error,
        events: view
            .items
            .iter()
            .filter_map(|item| event_of(item, now, views, notes))
            .collect(),
        date,
    });
    Some(held::Calendar {
        today: date,
        days: days.collect(),
        beyond: calendar::no_such_day(feed),
    })
}

impl Server {
    /// What the Calendar view holds, beside the other `views`, whose tickets
    /// and PRs its events name.
    pub(super) fn calendar_held(&self, view: &View, views: &[View]) -> Option<held::Calendar> {
        if !view.loaded {
            return None;
        }
        let kept = &self.part::<MissionState>().calendar_notes;
        let notes = |id: &str| kept.get(id).map_or(&[][..], |(_, lines)| lines.as_slice());
        let feed = &self.part::<Day>().feed;
        calendar_of(&view.data, feed, &util::local_now(), views, &notes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::day::calendar::{Attendee, Fetched, Look, Ref, SavedDay, calendar_view};

    fn noon() -> Zoned {
        jiff::civil::date(2026, 11, 6)
            .at(12, 0, 0, 0)
            .to_zoned(jiff::tz::TimeZone::UTC)
            .unwrap()
    }

    fn day(date: &str, events: Vec<CalEvent>) -> SavedDay {
        SavedDay {
            date: date.into(),
            updated: noon().timestamp().as_millisecond(),
            source: Some("ical".into()),
            events,
        }
    }

    fn review(date: &str) -> CalEvent {
        let person = |name: &str, reply: &str, is_you: bool| Attendee {
            name: name.into(),
            reply: reply.into(),
            is_you,
            ..Attendee::default()
        };
        CalEvent {
            title: "Design review".into(),
            start: Some(format!("{date}T15:00:00Z")),
            end: Some(format!("{date}T16:00:00Z")),
            you: "not answered".into(),
            join: Some("https://meet.google.com/x".into()),
            id: Some(format!("review-{date}")),
            refs: vec![Ref {
                id: "ABC-142".into(),
                url: None,
            }],
            attendees: vec![
                person("Ana Ruiz", "going", false),
                person("Sam", "not answered", true),
            ],
            organizer: Some("Ana Ruiz".into()),
            ..CalEvent::default()
        }
    }

    #[test]
    fn it_holds_each_day_read_with_what_is_known_of_its_events() {
        let days = [
            day("2026-11-06", vec![review("2026-11-06")]),
            day("2026-11-07", Vec::new()),
            day("2026-11-08", Vec::new()),
            day("2026-11-09", vec![review("2026-11-09")]),
        ];
        let mut feed = Feed::default();
        let today = days[0].clone();
        let days = days.into_iter().map(|d| (d.date.clone(), d));
        feed.take(Fetched::Day(today, days.collect()), 1);
        let now = noon();
        let today = calendar_view(&Look {
            feed: &feed,
            saved: None,
            looping: false,
            now: &now,
            moves: &Default::default(),
        });
        let lines = [NoteLine {
            note: "Web".into(),
            item: "Pick a sidebar".into(),
            plan: Some("Plan - Condensed sidebar".into()),
            needs_choice: true,
        }];
        let notes = |id: &str| match id {
            "review-2026-11-06" => &lines[..],
            _ => &[],
        };
        let held = calendar_of(&today, &feed, &now, &[], &notes).unwrap();
        assert_eq!(held.today, "2026-11-06");
        let dates: Vec<&str> = held.days.iter().map(|d| d.date.as_str()).collect();
        assert_eq!(
            dates,
            ["2026-11-06", "2026-11-07", "2026-11-08", "2026-11-09"]
        );
        let monday = held::NextDay {
            date: "2026-11-09".into(),
            passes_weekend: true,
        };
        assert_eq!(held.days[0].next, Some(monday));
        assert_eq!(held.days[3].next, None);
        assert_eq!(held.days[3].wrong, None);

        let event = &held.days[0].events[0];
        assert_eq!(event.item.0, "review-2026-11-06");
        assert_eq!(event.you, held::EventReply::NotAnswered);
        assert_eq!(event.call.as_ref().unwrap().place, "Google Meet");
        let who = event.attendees.iter().map(|a| (a.organizes, a.is_you));
        assert_eq!(
            who.collect::<Vec<_>>(),
            [(true, false), (false, true)],
            "Ana's meeting, and you"
        );
        let work = event.work.iter();
        let work = work.map(|w| (w.id.as_deref().unwrap_or(&w.title), w.state));
        assert_eq!(
            work.collect::<Vec<_>>(),
            [
                ("ABC-142", is::ItemState::Idle),
                ("Pick a sidebar", is::ItemState::NeedsYou)
            ]
        );
        assert_eq!(held.days[3].events[0].work.len(), 1, "no note names it");
    }

    #[test]
    fn a_calendar_not_set_up_holds_no_days() {
        let setup = ViewData {
            setup: Some("Set it up".into()),
            ..ViewData::default()
        };
        let none = |_: &str| -> &[NoteLine] { &[] };
        let feed = Feed::default();
        assert_eq!(calendar_of(&setup, &feed, &noon(), &[], &none), None);
        // With today alone saved, it says why there are no others.
        let today = ViewData::default();
        let held = calendar_of(&today, &feed, &noon(), &[], &none).unwrap();
        assert_eq!(held.days.len(), 1);
        assert!(held.beyond.starts_with("Only today is saved"));
    }
}

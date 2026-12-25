//! The Calendar view as mission control asks for it (`MissionView`): the
//! day the part reads from its feed, or another day of the feed a client
//! moved to with `h` and `l` (or its `m` menu); each event's menu (board
//! 54); and what the day drawn beside its events needs: the next working
//! day, the photos of who is going, and the note items naming the chosen
//! event, read off the task. The day itself is drawn by
//! `mission::calendar`.

use std::time::Duration;

use super::Day;
use super::calendar::{self, CalEvent, Rsvp};
use crate::items::{Item, ViewData};
use crate::mission::MissionState;
use crate::mission::choices::{Choice, Ctx, Do, add_hand_offs, choice, handoff};
use crate::mission::mission_view::{Asking, Canvas, Hints, MissionView};
use crate::mission::views::{Group, View, ViewId};
use crate::mission::{Focus, Mission, MissionEvent};
use crate::mux::input::{Key, KeyCode};
use crate::mux::server::{ClientId, Event, Server};
use crate::sidebar::serve::Notices;
use crate::ui::kit::Tone;
use crate::{settings, util};

/// Today's meetings.
pub const ID: ViewId = ViewId::new("calendar");

/// How long the note items naming an event are kept before they are read
/// again.
const NOTES_EVERY: Duration = Duration::from_secs(5 * 60);

/// Its `m` menu's options.
const TODAY: &str = "today";
const DAY_BEFORE: &str = "day-before";
const DAY_AFTER: &str = "day-after";

pub struct CalendarView;

impl MissionView for CalendarView {
    /// A day's cell leaves out what is over today and the all-day events.
    fn hidden_in_cell(&self, view: &View, item: &Item, _rows: usize, today: bool) -> bool {
        crate::mission::calendar::is_day(view)
            && ((today && item.state == crate::items::State::Idle)
                || item.group.as_deref() == Some("All day"))
    }

    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        "Calendar"
    }

    fn about(&self) -> &'static str {
        "today's meetings"
    }

    fn detail(&self) -> &'static str {
        "Today laid out as Google Calendar's Day view, read from its iCal feed every five minutes, else from what /today last saved. Enter joins a call or answers an invitation. Settings' \"Calendar\" (view_calendar)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "calendar"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Day, 0)
    }

    fn data(&self, s: &mut Server, _asking: &Asking<'_>) -> Option<ViewData> {
        settings::is_on(settings::Key::VIEW_CALENDAR).then(|| s.part::<Day>().calendar.clone())
    }

    /// Meetings, not things to deal with: nothing.
    fn nav(&self, _view: &View) -> (usize, Tone) {
        (0, Tone::Dim)
    }

    fn hints(&self, _v: &View, _m: &Mission) -> Hints {
        Hints {
            moves: &[("jk", "events"), ("hl", "day")],
            rest: &[],
            ..Hints::default()
        }
    }

    /// The day the client moved to, from the feed's days; one the feed no
    /// longer has goes back to today.
    fn for_client(&self, s: &mut Server, m: &mut Mission, v: &mut View) {
        let Some(date) = m.calendar_day.clone() else {
            return;
        };
        let now = util::local_now();
        match calendar::other_day_view(&s.part::<Day>().feed, &date, &now) {
            Ok(data) if date != util::ymd(&now) => {
                v.loaded = true;
                v.data = data;
            }
            _ => m.calendar_day = None,
        }
    }

    fn came_to(&self, s: &mut Server) {
        s.with(|p: &mut Day, ctx| p.calendar_opened(ctx));
    }

    /// The chosen event brings its photos and notes, and h and l move a
    /// day.
    fn moves_prepare(&self, _v: &View) -> bool {
        true
    }

    /// The next working day after the day shown, the note items that name
    /// the chosen event or what it names (read off the task, kept a few
    /// minutes per event), and the photos of who is going to it, those
    /// loaded.
    fn extras(&self, s: &mut Server, m: &mut Mission) {
        let today = util::ymd(&util::local_now());
        let date = m.calendar_day.clone().unwrap_or(today);
        m.snap.calendar_next = calendar::next_day(&s.part::<Day>().feed, &date, &m.snap.tz);
        let Some(item) = m.chosen_item().cloned() else {
            return;
        };
        let Ok(event) = serde_json::from_value::<CalEvent>(item.data.clone()) else {
            return;
        };
        // An attendee's photo sends their address to Linear or Slack, so
        // only with its own setting on.
        if settings::is_on(settings::Key::CALENDAR_PHOTOS) {
            for who in crate::mission::calendar::people(&event) {
                if let Some(photo) = s.with(|p: &mut crate::photos::Photos, ctx| p.photo(ctx, &who))
                {
                    m.snap.photos.insert(who, photo);
                }
            }
        }
        // The note items show in the pane beside the day.
        let kept = s.part::<MissionState>().calendar_notes.get(&item.id);
        if let Some((_, lines)) = kept {
            m.snap.calendar_notes = lines.clone();
        }
        if kept.is_none_or(|(at, _)| at.elapsed() >= NOTES_EVERY) {
            read_notes(s, item.id.clone(), &event);
        }
    }

    /// A key pressed with it in front, whole and on today, is the calendar
    /// looked at: what it shows is seen. Its cell among several views
    /// leaves events out, so isn't the whole day looked at.
    fn keyed(&self, s: &mut Server, m: &Mission) {
        let is_whole = m.grid.is_none()
            && m.calendar_day.is_none()
            && m.filter.as_ref().is_none_or(|f| f.typed().is_empty());
        if is_whole {
            looked_at(s);
        }
    }

    /// As Google Calendar's Day view where it is a day, else the list.
    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        if !crate::mission::calendar::is_day(v) {
            crate::mission::render::list(v, c.cols, c.rows, m, 0, c.lines, c.hits);
            return;
        }
        let snap = &m.snap;
        let look = crate::mission::calendar::Look {
            cols: c.cols,
            rows: c.rows.saturating_sub(1 + c.lines.len()),
            cursor: usize::try_from(m.cursor).ok(),
            tz: &snap.tz,
            now_ms: snap.now_secs * 1000,
            theme: &snap.theme,
            top_row: c.lines.len(),
            caps: snap.caps,
            date: m.calendar_day.as_deref().and_then(|d| d.parse().ok()),
            next: snap.calendar_next.as_ref(),
            work: &snap.views,
            notes: &snap.calendar_notes,
            side_top: m.side_top(),
        };
        let (day, at, avatars) = crate::mission::calendar::day(v, &look);
        c.lines.extend(day);
        c.hits.extend(at);
        c.meters.extend(avatars);
    }

    /// Board 54's order: joining first, so Enter twice joins, then the
    /// answers its invitation takes, then the event in Google Calendar and
    /// its call's link.
    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        let mut out = Vec::new();
        let Ok(e) = serde_json::from_value::<CalEvent>(item.data.clone()) else {
            return out;
        };
        let meet = e
            .join
            .as_deref()
            .is_some_and(|j| j.contains("meet.google.com"));
        if let Some(join) = &e.join {
            let label = if meet {
                "Join the Meet"
            } else {
                "Join its call"
            };
            out.push(choice('o', label, Do::OpenCalendar(join.clone())));
        }
        let offered = calendar::rsvp_choices(&e);
        for (r, key, label) in [
            (Rsvp::Yes, 'y', "Going"),
            (Rsvp::No, 'n', "Not going"),
            (Rsvp::Maybe, 'm', "Maybe"),
        ] {
            if offered.contains(&r) {
                out.push(choice(key, label, Do::Rsvp(Box::new(e.clone()), r)));
            }
        }
        if let Some(link) = &e.link {
            out.push(choice(
                'g',
                "Open in Google Calendar",
                Do::OpenCalendar(link.clone()),
            ));
        }
        if let Some(join) = &e.join {
            let label = if meet {
                "Copy the Meet link"
            } else {
                "Copy its call's link"
            };
            out.push(choice('c', label, Do::Copy(join.clone())));
        }
        for (i, r) in e.refs.iter().enumerate() {
            if let Some(url) = &r.url {
                out.push(choice(
                    char::from_digit(i as u32 + 1, 10).unwrap_or('#'),
                    format!("Read {} here", r.id),
                    Do::ReadHere(url.clone()),
                ));
            }
        }
        add_hand_offs(&mut out, handoff("meeting", item), ctx);
        out
    }

    /// A meeting's tickets alone: its lines say what its own Enter did in
    /// the sidebar, which isn't this menu's first.
    fn notice_body(&self, item: &Item) -> Option<String> {
        Some(item.detail.clone())
    }

    /// An event's choices keep their keys, unshown (board 54).
    fn menu_keyed(&self) -> bool {
        true
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }

    /// Today and the days either side, while it has a day to show.
    fn view_acts(&self, _s: &Server, m: &Mission) -> Vec<(String, &'static str)> {
        if m.current().is_some_and(|v| v.data.setup.is_some()) {
            return Vec::new();
        }
        vec![
            ("Go to today".into(), TODAY),
            ("The day before".into(), DAY_BEFORE),
            ("The day after".into(), DAY_AFTER),
        ]
    }

    fn view_act(&self, s: &mut Server, client: ClientId, act: &str) {
        let Some(mut m) = s.take_mission(client) else {
            return;
        };
        match act {
            TODAY => {
                m.calendar_day = None;
                m.cursor = 0;
                m.side = None;
            }
            DAY_BEFORE => step_day(s, client, &mut m, -1),
            DAY_AFTER => step_day(s, client, &mut m, 1),
            _ => {}
        }
        m.taken_at = None;
        s.put_mission(client, m);
    }

    /// With its day drawn, `h` and `l` move a day (`j` and `k` still walk
    /// every event). What acts on the chosen event is in its menu, which
    /// Enter opens.
    fn key(&self, s: &mut Server, client: ClientId, m: &mut Mission, k: Key) -> bool {
        let Some(by) = day_key(m, k) else {
            return false;
        };
        step_day(s, client, m, by);
        true
    }
}

/// Another day than today, as the view shows it.
pub(crate) fn on_day(s: &Server, date: &str) -> Option<ViewData> {
    calendar::other_day_view(&s.part::<Day>().feed, date, &util::local_now()).ok()
}

/// The day an event's item is on, when it isn't one of today's (`view`):
/// the macOS app shows the other days by itself, and asks for an event's
/// menu by its item alone.
pub(crate) fn day_holding(s: &Server, view: &View, item: &str) -> Option<ViewData> {
    let holds = |data: &ViewData| data.items.iter().any(|i| i.id == item);
    if holds(&view.data) {
        return None;
    }
    let feed = &s.part::<Day>().feed;
    let now = util::local_now();
    let mut days = feed.days.keys();
    days.find_map(|date| {
        calendar::other_day_view(feed, date, &now)
            .ok()
            .filter(holds)
    })
}

/// Reads the note items naming the event a client that draws the views
/// itself has chosen, unless they were read a few minutes ago.
pub(crate) fn chosen_in_the_app(s: &mut Server, item: &str) {
    let kept = s.part::<MissionState>().calendar_notes.get(item);
    if kept.is_some_and(|(at, _)| at.elapsed() < NOTES_EVERY) {
        return;
    }
    let now = util::local_now();
    let day = s.part::<Day>();
    let others = day.feed.days.keys();
    let others = others.filter_map(|d| calendar::other_day_view(&day.feed, d, &now).ok());
    let found = std::iter::once(day.calendar.clone())
        .chain(others)
        .flat_map(|data| data.items)
        .find(|i| i.id == item);
    if let Some(event) = found.and_then(|i| serde_json::from_value::<CalEvent>(i.data).ok()) {
        read_notes(s, item.to_string(), &event);
    }
}

/// It was looked at whole, on today: its changes are seen.
pub(crate) fn looked_at(s: &mut Server) {
    let looked = settings::is_on(settings::Key::CALENDAR_CHANGES)
        && s.part::<Notices>().list.contains_key("calendar");
    if looked {
        s.with(|p: &mut Day, ctx| p.calendar_looked_at(ctx));
    }
}

/// The days `h` and `l` move. A day shown as a list (an empty one the feed
/// failed since, today or another) still moves a day, or there would be no
/// way past it.
fn day_key(m: &Mission, k: Key) -> Option<i64> {
    m.current().filter(|v| v.data.setup.is_none())?;
    if !k.mods.is_empty() {
        return None;
    }
    match k.code {
        KeyCode::Char('h') | KeyCode::Left => Some(-1),
        KeyCode::Char('l') | KeyCode::Right => Some(1),
        _ => None,
    }
}

/// The client's Calendar `by` days on, or why it can't be.
fn step_day(s: &mut Server, client: ClientId, m: &mut Mission, by: i64) {
    let now = util::local_now();
    match step(&s.part::<Day>().feed, m.calendar_day.as_deref(), by, &now) {
        Ok(day) => {
            m.calendar_day = day;
            m.cursor = 0;
            m.side = None;
            // A keycap's focus was for the event left behind.
            if matches!(m.focus, Some(Focus::Key(_))) {
                m.focus = Some(Focus::Item);
            }
        }
        Err(why) => s.say(Some(client), &why),
    }
}

/// The day `by` days from the one the Calendar shows (`None` is today):
/// `None` for today, else its date while the feed was read for it; `Err`
/// says why it can't be shown.
fn step(
    feed: &calendar::Feed,
    shown: Option<&str>,
    by: i64,
    now: &jiff::Zoned,
) -> Result<Option<String>, String> {
    let today = now.date();
    let from = shown
        .and_then(|d| d.parse::<jiff::civil::Date>().ok())
        .unwrap_or(today);
    let to = from
        .checked_add(jiff::Span::new().days(by))
        .map_err(|e| e.to_string())?;
    if to == today {
        return Ok(None);
    }
    let date = to.to_string();
    calendar::other_day_view(feed, &date, now)?;
    Ok(Some(date))
}

/// Reads, off the task, the note items that name an event or what it
/// names, one read at a time; local alone, never sent.
fn read_notes(s: &mut Server, id: String, event: &CalEvent) {
    let busy = &mut s.part_mut::<MissionState>().calendar_notes_busy;
    if *busy || tokio::runtime::Handle::try_current().is_err() {
        return;
    }
    *busy = true;
    let title = event.title.clone();
    // Each ticket or PR by its id and by its link, which a note may name
    // it by instead.
    let refs: Vec<String> = event
        .refs
        .iter()
        .flat_map(|r| std::iter::once(r.id.clone()).chain(r.url.clone()))
        .collect();
    let tx = s.tx.clone();
    tokio::task::spawn_blocking(move || {
        let dir = crate::notes::store::notes_dir();
        let lines = crate::mission::calendar::notes_naming(&dir, &title, &refs);
        let _ = tx.send(Event::to::<MissionState>(MissionEvent::CalendarNotes(
            id, lines,
        )));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::render::tests::mission;
    use crate::mux::input::Mods;

    fn calendar_mission() -> Mission {
        let event = |id: &str, title: &str, h: u32, extra: serde_json::Value| {
            let mut data = serde_json::json!({
                "title": title,
                "start": format!("2026-11-02T{h:02}:00:00Z"),
                "end": format!("2026-11-02T{h:02}:30:00Z"),
            });
            if let (Some(d), Some(x)) = (data.as_object_mut(), extra.as_object()) {
                d.extend(x.clone());
            }
            Item::new(id, title).data(data)
        };
        let view = View {
            id: ID,
            title: "Calendar".into(),
            data: ViewData {
                items: vec![
                    event(
                        "g1",
                        "Standup",
                        9,
                        serde_json::json!({ "join": "https://meet.google.com/x" }),
                    ),
                    event("g2", "Review", 10, serde_json::json!({ "you": "yours" })),
                ],
                at: Some(1),
                ..ViewData::default()
            },
            loaded: true,
        };
        let mut m = mission(Vec::new(), vec![view]);
        m.view = 1;
        m
    }

    #[test]
    fn the_calendars_keys_move_a_day_and_leave_its_actions_to_its_menu() {
        let key = |c: char| Key::new(KeyCode::Char(c), Mods::NONE);
        let m = calendar_mission();
        assert_eq!(day_key(&m, key('l')), Some(1));
        assert_eq!(day_key(&m, key('h')), Some(-1));
        assert!(
            day_key(&m, key('j')).is_none(),
            "j walks the events, as everywhere"
        );
        for c in ['o', 'y', 'n', 'm'] {
            assert_eq!(day_key(&m, key(c)), None, "{c} is in the event's menu");
        }
    }

    #[test]
    fn h_and_l_move_a_day_through_the_feeds_days_and_say_why_not_past_them() {
        use crate::day::calendar::{Feed, SavedDay};
        let now = jiff::civil::date(2026, 11, 2)
            .at(12, 0, 0, 0)
            .to_zoned(jiff::tz::TimeZone::UTC)
            .unwrap();
        let alone = Feed::default();
        let said = step(&alone, None, 1, &now).unwrap_err();
        assert!(said.starts_with("Only today is saved"), "{said}");
        let mut feed = Feed::default();
        for date in ["2026-11-01", "2026-11-02", "2026-11-03"] {
            feed.days.insert(
                date.into(),
                SavedDay {
                    date: date.into(),
                    ..SavedDay::default()
                },
            );
        }
        assert_eq!(step(&feed, None, 1, &now), Ok(Some("2026-11-03".into())));
        assert_eq!(
            step(&feed, Some("2026-11-03"), -1, &now),
            Ok(None),
            "back to today"
        );
        assert_eq!(step(&feed, None, -1, &now), Ok(Some("2026-11-01".into())));
        let mut m = calendar_mission();
        m.snap.views[0].data.items.clear();
        m.snap.views[0].data.error = Some("Google answered 500".into());
        assert_eq!(
            day_key(&m, Key::new(KeyCode::Char('l'), Mods::NONE)),
            Some(1),
            "an empty today the feed failed since moves on too"
        );
        m.calendar_day = Some("2026-11-03".into());
        m.snap.views[0].data.items.clear();
        m.snap.views[0].data.error = Some("Google answered 500".into());
        assert_eq!(
            day_key(&m, Key::new(KeyCode::Char('h'), Mods::NONE)),
            Some(-1),
            "an empty day the feed failed since still moves back"
        );
        let mut gone = feed.clone();
        gone.take(crate::day::calendar::Fetched::NoAddress, 2);
        assert!(
            step(&gone, None, 1, &now)
                .unwrap_err()
                .starts_with("Only today"),
            "an address taken away takes its days with it"
        );
        let past = step(&feed, Some("2026-11-03"), 1, &now).unwrap_err();
        assert!(past.contains("two weeks ahead"), "{past}");
        // A feed failing since says so on the other days too.
        feed.failed("Google answered 500".into(), 1);
        let other = crate::day::calendar::other_day_view(&feed, "2026-11-03", &now).unwrap();
        assert_eq!(other.error.as_deref(), Some("Google answered 500"));
    }
}

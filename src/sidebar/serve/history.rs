//! The notifications' history on the server (`sidebar::history`): read once
//! as it starts, every source's list recorded as `set_notices` takes it, a
//! notification dismissed or read marked so, what one led to recorded where
//! it is known, and the changed days written on the tick, one write at a
//! time, all off the server's task but the recording itself.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap};

use super::super::history::{self, Entry, Sidebar};
use crate::mux::part::{Ctx, Part};
use crate::mux::server::{Event, Server};
use crate::settings::Key;
use crate::{settings, util};

impl Server {
    /// Whether notifications are kept: the history's setting, under the
    /// sidebar's notifications.
    pub(crate) fn notice_history_on() -> bool {
        settings::is_on(Key::SIDEBAR_NOTIFICATIONS) && settings::is_on(Key::NOTIFICATION_HISTORY)
    }

    /// Reads the kept days off the server's task, as the server starts.
    pub(crate) fn notice_history_load(&mut self) {
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let read = history::read(&history::dir());
            let _ = tx.send(Event::Run(Box::new(move |ctx| {
                ctx.notice_history_read(read)
            })));
        });
    }

    /// The kept days read, then every source that has given its list since
    /// the server started recorded as its list is now: one the sidebar
    /// showed when the server last stopped and no longer does is older,
    /// one a source gives again shown, one new since it started an entry.
    /// Nothing is recorded before, so a source answering first never
    /// stands in for what was kept of the same notification, and a source
    /// yet to answer is recorded when it does.
    pub(crate) fn notice_history_read(&mut self, read: BTreeMap<String, Vec<Entry>>) {
        let h = &mut self.part_mut::<Notices>().history;
        h.take_loaded(read);
        let sources = h.answered.clone();
        for source in sources {
            self.notice_history_record(&source);
        }
        let shown: Vec<String> = self.part::<Notices>().list.keys().cloned().collect();
        for source in shown {
            self.notice_came_refresh(&source);
        }
        self.mission_changed();
    }

    /// When the history says each of a source's untimed notifications came,
    /// kept for `notice_time`, which the sidebar asks on every draw.
    pub(crate) fn notice_came_refresh(&mut self, source: &str) {
        let notices = self.part_mut::<Notices>();
        notices.came.retain(|(s, _), _| s != source);
        if !Self::notice_history_on() {
            return;
        }
        let ids: Vec<String> = notices
            .list
            .get(source)
            .map(|items| {
                items
                    .iter()
                    .filter(|i| i.time.is_none())
                    .map(|i| i.id.clone())
                    .collect()
            })
            .unwrap_or_default();
        for id in ids {
            if let Some(at) = notices.history.came(source, &id) {
                notices.came.insert((source.to_string(), id), at);
            }
        }
    }

    /// A source's notifications as they are now, recorded.
    pub(crate) fn notice_history_record(&mut self, source: &str) {
        // A source counts as having answered once it lists something: an
        // empty list may be one it gives before it has read anything (the
        // calendar before its feed answers).
        let notices = self.part_mut::<Notices>();
        let h = &mut notices.history;
        if notices.list.contains_key(source) {
            h.answered.insert(source.to_string());
        }
        if !Self::notice_history_on() || !h.loaded || !h.answered.contains(source) {
            return;
        }
        let items = notices.list.get(source).map(Vec::as_slice).unwrap_or(&[]);
        let tz = jiff::tz::TimeZone::system();
        if h.record(source, items, util::now_ms(), &tz) {
            self.mission_changed();
        }
    }

    /// A notification put out of the sidebar by you: dismissed, or read.
    /// With `late`, read over dismissed too (`History::mark`).
    pub(crate) fn notice_history_mark(&mut self, source: &str, id: &str, how: Sidebar, late: bool) {
        let h = &mut self.part_mut::<Notices>().history;
        if Self::notice_history_on() && h.mark(source, id, how, late) {
            self.mission_changed();
        }
    }

    /// A source's notifications put away by you, as dismissed: the one
    /// with this id, or every one it shows.
    pub(crate) fn notices_dismissed(&mut self, source: &str, id: Option<&str>) {
        let ids: Vec<String> = match id {
            Some(id) => vec![id.to_string()],
            None => self
                .part::<Notices>()
                .list
                .get(source)
                .map(|items| items.iter().map(|i| i.id.clone()).collect())
                .unwrap_or_default(),
        };
        for id in ids {
            self.notice_history_mark(source, &id, Sidebar::Dismissed, false);
        }
    }

    /// A source's notifications kept in the history as dismissed without the
    /// sidebar ever showing them (what a setting keeps quiet), and none of
    /// the source's left in the sidebar.
    pub(crate) fn notices_put_away(&mut self, source: &str, items: Vec<crate::items::Item>) {
        let ids: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
        self.set_notices(source, items);
        for id in ids {
            self.notice_history_mark(source, &id, Sidebar::Dismissed, false);
        }
        self.set_notices(source, Vec::new());
    }

    /// What a notification led to, in a few words ("you went to tab 5"):
    /// the occurrence that came at `occurrence` when given, else its
    /// latest.
    pub(crate) fn led_to(&mut self, source: &str, id: &str, occurrence: Option<i64>, words: &str) {
        let h = &mut self.part_mut::<Notices>().history;
        if Self::notice_history_on() && h.led_to(source, id, occurrence, words, util::now_ms()) {
            self.mission_changed();
        }
    }
}

/// The sidebar's notifications and their history.
#[derive(Default)]
pub struct Notices {
    /// By the source that gave them ("calendar", "new-notes", "habits",
    /// "autopilot"): each source sets its whole list, which the sidebar
    /// shows under the tabs.
    pub list: BTreeMap<String, Vec<crate::items::Item>>,
    /// Each notification with no time of its own, by its source and id:
    /// its words, when this server first saw it, and when they last
    /// changed after that, what orders it among the sources
    /// (`notice_time`), since one updated in place (autopilot's said
    /// line) is new again.
    pub changed: HashMap<(String, String), (String, i64, Option<i64>)>,
    /// When the history says each notification with no time of its own
    /// came, by its source and id, looked up as its source's list or the
    /// history changes rather than on every draw.
    pub came: HashMap<(String, String), i64>,
    /// Every notification of the last two weeks, by day, and whether a
    /// write of its changed days is under way (src/sidebar/history.rs).
    pub history: history::History,
    writing: bool,
}

/// The history's changed days written.
struct Written;

impl Notices {
    /// The kept notifications, the newest first, each as the sidebar has it
    /// now: what the Notifications view lists and counts.
    pub fn kept(&self) -> Vec<Cow<'_, Entry>> {
        let mut kept = Vec::new();
        for e in self.history.newest_first() {
            let list = self.list.get(&e.source);
            kept.push(crate::mission::history::as_listed(
                e,
                list.map(Vec::as_slice),
            ));
        }
        kept
    }
}

impl Part for Notices {
    fn name(&self) -> &'static str {
        "the notifications"
    }

    /// The days past the kept ones let go, and the changed days written,
    /// once the files have been read and no write is under way.
    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        // Off, nothing more is kept.
        let h = &mut self.history;
        if !Server::notice_history_on() || !h.loaded || self.writing {
            return;
        }
        let today = history::day_of(util::now_ms(), &jiff::tz::TimeZone::system());
        let gone = h.prune(&today);
        let days = h.take_changed();
        if days.is_empty() && gone.is_empty() {
            return;
        }
        self.writing = true;
        let to = ctx.to::<Self>();
        tokio::task::spawn_blocking(move || {
            history::write(&history::dir(), &days, &gone);
            to.send(Written);
        });
    }

    fn on_event(&mut self, _ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if event.is::<Written>() {
            self.writing = false;
        }
    }
}

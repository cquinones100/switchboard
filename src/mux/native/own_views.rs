//! Mission control as the client draws it itself, over its workspace, from
//! the views the core protocol sends (src/mux/frontends/views.rs), for a
//! native client that said it does as it attached: the macOS app. The server opens nothing of
//! its own for it but M-j's and M-o's pickers. It tells the client which view
//! to open on, wherever mission control opens, and the client says which view
//! it has in front, so the session's places (src/mux/trail.rs) hold a view
//! left there as they do one a terminal shows.
//!
//! What is typed over it is the client's, but for the workspace's own
//! keys, which come here (`own_views_take`) and do what they do in mission
//! control: go to a tab, back and forward, the notifications.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use super::wire::{ToNative, Viewing};
use crate::day::{calendar_view, slack_view};
use crate::extras::commands::NOTIFICATIONS;
use crate::items::Item;
use crate::mission::grid::TABS;
use crate::mission::mission_view::{self, MissionView};
use crate::mission::slack_board;
use crate::mission::slack_told;
use crate::mission::views::{self, View};
use crate::mission::{Mission, NoticeLook, Opening, ViewId, choices, history};
use crate::mission::{notifications_view, work_map_view};
use crate::mux::input::{Input, Key, Parsed};
use crate::mux::keys::Action;
use crate::mux::server::{Client, ClientId, Server};
use crate::mux::trail::Left;
use crate::settings;
use crate::sidebar::notices;
use crate::ui::Handed;
use crate::ui::picture::Picture;
use crate::ui::pictures::Pictures;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OwnViews {
    draws: bool,
    /// What it has in front.
    viewing: Option<Viewing>,
    /// That view as a place of its session's: its slug, and how it stands.
    #[serde(default)]
    place: Option<(String, Left)>,
    /// The Slack messages it has shown since it came to that view.
    #[serde(skip)]
    slack: HashMap<String, Item>,
}

impl OwnViews {
    pub fn new(draws: bool) -> OwnViews {
        OwnViews {
            draws,
            ..OwnViews::default()
        }
    }
}

impl Client {
    /// The view a client that draws its own has in front, as a place of its
    /// session's.
    pub(in crate::mux) fn own_place(&self) -> Option<&(String, Left)> {
        self.native.as_ref()?.own_views.place.as_ref()
    }
}

impl Server {
    fn own_views(&mut self, id: ClientId) -> Option<&mut OwnViews> {
        let native = self.clients.get_mut(&id)?.native.as_mut()?;
        Some(&mut native.own_views).filter(|v| v.draws)
    }

    /// Has a client that draws the views itself open mission control on the one
    /// asked for, as it was `left`; whether it is one, and this isn't a
    /// picker. A view that is off opens the tabs, as in a terminal.
    pub(crate) fn opens_own_view(&mut self, id: ClientId, how: &Opening, left: &Left) -> bool {
        if self.own_views(id).is_none() {
            return false;
        }
        let view = match how {
            // The server's to draw, in a window of its own: the client closes
            // its mission control as that takes the keys.
            Opening::Picker(_) => {
                self.native_viewing(id, None);
                return false;
            }
            Opening::Tabs => TABS.to_string(),
            Opening::Settings => crate::mission::settings_view::ID.key().to_string(),
            Opening::View(slug) => self.key_of_slug(slug),
        };
        let item = left.item.as_deref();
        let item = item.map(|item| self.stands_for(&view, item, left.occurrence));
        let filter = left.filter.clone();
        let others = Vec::new();
        let open = Viewing {
            view,
            item,
            filter,
            others,
            day: None,
        };
        // The tab's, which is out of sight, and passes on the keys it has no
        // use for.
        self.close_overlays(id, "history");
        self.tell_native(id, ToNative::OpenView(open.clone()));
        self.native_viewing(id, Some(open));
        true
    }

    /// Closes mission control on a client that has a view of its own in front,
    /// for what it left it for, so the coordinator beside the tab has the keys
    /// no more; whether it had one.
    pub(crate) fn close_own_views(&mut self, id: ClientId) -> bool {
        let has_closed = self.shut_own_views(id);
        if has_closed {
            self.has_left_own_view(id);
            #[cfg(feature = "coordinator")]
            self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.unfocus(ctx, id));
        }
        has_closed
    }

    /// The same, back to the tab as it was left, with the keys where they
    /// were.
    pub(crate) fn shut_own_views(&mut self, id: ClientId) -> bool {
        let Some(own) = self.own_views(id) else {
            return false;
        };
        let Some(was) = own.viewing.take() else {
            return false;
        };
        own.place = None;
        self.left_own_views(id, &was, None);
        self.tell_native(id, ToNative::CloseViews {});
        true
    }

    /// A client that draws its own views, the one last used.
    pub(in crate::mux) fn draws_own_views(&self) -> Option<ClientId> {
        let clients = self.clients.values();
        let draws = |c: &&Client| c.native.as_ref().is_some_and(|n| n.own_views.draws);
        clients
            .filter(draws)
            .max_by_key(|c| c.activity)
            .map(|c| c.id)
    }

    /// The view a client that draws its own has in front, none on the
    /// workspace.
    pub(crate) fn own_view_in_front(&self, id: ClientId) -> Option<&str> {
        let native = self.clients.get(&id)?.native.as_ref()?;
        Some(&native.own_views.viewing.as_ref()?.view)
    }

    /// That view as the client shows it, unless it is the tabs, with the
    /// chosen row's place: for the commands that read the view in front.
    pub(crate) fn own_view_shown(&mut self, id: ClientId) -> Option<(View, Option<usize>)> {
        let now = self.own_views(id)?.viewing.clone()?;
        let mut shown = self.view_now(&now.view)?;
        if shown.id == calendar_view::ID
            && let Some(other) = now.day.and_then(|day| calendar_view::on_day(self, &day))
        {
            shown.data = other;
        }
        let view = self.as_filtered(id, &shown);
        let mut items = view.data.items.iter();
        let chosen = items.position(|i| Some(history::own_id(i)) == now.item);
        Some((view, chosen))
    }

    /// The filter a client that draws its own views has on one, none when it
    /// isn't the one in front there.
    fn filter_on(&self, id: ClientId, view: &View) -> &str {
        let native = self.clients.get(&id).and_then(|c| c.native.as_ref());
        let now = native.and_then(|n| n.own_views.viewing.as_ref());
        let now = now.filter(|now| now.view == view.key());
        now.and_then(|now| now.filter.as_deref())
            .unwrap_or_default()
    }

    pub(in crate::mux) fn is_filtered(&self, id: ClientId, view: &View) -> bool {
        !self.filter_on(id, view).trim().is_empty()
    }

    /// Mission control as a client that draws its own views has it, for the
    /// options of a view's menu that go by the chosen day, or, given the
    /// view, by its chosen item.
    pub(crate) fn own_mission(&self, id: ClientId, view: Option<&View>) -> Mission {
        let now = crate::util::local_now();
        let native = self.clients.get(&id).and_then(|c| c.native.as_ref());
        let viewing = native.and_then(|n| n.own_views.viewing.as_ref());
        let mut mission = Mission::new();
        mission.snap.now_secs = now.timestamp().as_second();
        mission.snap.tz = now.time_zone().clone();
        mission.reminders_day = viewing.and_then(|v| v.day.as_ref()?.parse().ok());
        if let Some((view, now)) = view.zip(viewing).filter(|(v, now)| v.key() == now.view) {
            let mut items = view.data.items.iter();
            let chosen = items.position(|i| Some(history::own_id(i)) == now.item);
            mission.cursor = chosen.map_or(-1, |at| at as isize);
            mission.snap.views = vec![view.clone()];
            mission.view = 1;
        }
        mission
    }

    /// A view as a client that draws its own has it filtered.
    pub(in crate::mux) fn as_filtered(&self, id: ClientId, view: &View) -> View {
        views::shown(view, self.filter_on(id, view), None, &Default::default())
    }

    /// Whether a client shows one section of the Slack view at a time, that of
    /// its chosen row: with the view alone in front.
    pub(in crate::mux) fn shows_a_section(&self, id: ClientId, view: &View) -> bool {
        let native = self.clients.get(&id).and_then(|c| c.native.as_ref());
        let now = native.and_then(|n| n.own_views.viewing.as_ref());
        view.id == slack_view::ID && now.is_some_and(Viewing::is_slack_alone)
    }

    /// A view as a client that draws its own shows it: filtered, and of
    /// Slack's sections the one `item` is in, or the chosen row without one,
    /// once the client has said which that is.
    pub(in crate::mux) fn as_shown(&self, id: ClientId, view: &View, item: Option<&Item>) -> View {
        let shown = self.as_filtered(id, view);
        if !self.shows_a_section(id, view) {
            return shown;
        }
        let native = self.clients.get(&id).and_then(|c| c.native.as_ref());
        let now = native.and_then(|n| n.own_views.viewing.as_ref());
        let chosen = now.and_then(|now| now.item.as_deref());
        if item.is_none() && chosen.is_none() {
            return shown;
        }
        let rows = &shown.data.items;
        let chosen = rows.iter().find(|i| Some(i.id.as_str()) == chosen);
        match item.or(chosen) {
            Some(item) => slack_told::section_of(&shown, item),
            None => {
                let mut none = shown.clone();
                none.data.items.clear();
                none
            }
        }
    }

    /// Keeps up to date what the clients that draw their own views show, as
    /// drawing a view does.
    pub(in crate::mux) fn own_views_kept(&mut self) {
        let natives = self.clients.values().filter_map(|c| c.native.as_ref());
        let shown: Vec<&'static dyn MissionView> = natives
            .filter_map(|n| n.own_views.viewing.as_ref())
            .flat_map(Viewing::views)
            .filter_map(own_of)
            .collect();
        for view in shown {
            view.while_shown(self);
        }
        let ids: Vec<ClientId> = self.clients.keys().copied().collect();
        for id in ids {
            self.slack_shown(id);
            self.work_map_shown(id);
        }
    }

    /// Has the branch of the work chosen in the Work map counted, and those
    /// counted before kept up to date.
    fn work_map_shown(&mut self, id: ClientId) {
        let now = self.own_views(id).and_then(|own| own.viewing.as_ref());
        let map = now.filter(|now| now.view == work_map_view::ID.key());
        if let Some(item) = map.map(|now| now.item.clone()) {
            self.work_map_count(item.as_deref());
        }
        self.own_calendar_notes();
    }

    /// The event a chosen row of the Notifications view is about, a source's
    /// heading standing for its newest.
    fn event_of_notice(&mut self, chosen: &str) -> Option<String> {
        let id = match chosen.strip_prefix(history::GROUP) {
            Some(source) => {
                let all = self.view_now(notifications_view::ID.key())?;
                let items = all.data.items.iter().filter(|i| !views::is_header(i));
                let its =
                    items.filter(|i| notices::group_of(&choices::notice_of(i).0) == Some(source));
                its.rev().max_by_key(|i| i.time)?.id.clone()
            }
            None => history::item_of(chosen).0.to_string(),
        };
        let own = id.strip_prefix("meeting\t")?;
        Some(notices::id_in_its_view("meeting", own))
    }

    /// Has the notes read for the event a client that draws its own views
    /// shows: the one chosen in the Calendar, or a meeting's notification.
    pub(crate) fn own_calendar_notes(&mut self) {
        let natives = self.clients.values().filter_map(|c| c.native.as_ref());
        let viewing = natives.filter_map(|n| n.own_views.viewing.as_ref());
        let chosen = viewing.filter_map(|v| Some((v.view.clone(), v.item.clone()?)));
        let chosen: Vec<(String, String)> = chosen.collect();
        for (view, item) in chosen {
            let event = match view.as_str() {
                view if view == calendar_view::ID.key() => Some(item),
                view if view == notifications_view::ID.key() => self.event_of_notice(&item),
                _ => None,
            };
            if let Some(event) = event {
                calendar_view::chosen_in_the_app(self, &event);
            }
        }
    }

    /// What a client showed is seen once it shows something else: Slack's
    /// messages as the view is left, and the Calendar whole, as a key moves
    /// in it or leaves it.
    fn left_own_views(&mut self, id: ClientId, was: &Viewing, now: Option<&Viewing>) {
        // Another day than today says nothing of today's changes.
        let is_whole = was.others.is_empty() && was.filter.is_none() && was.day.is_none();
        let has_left = now.is_none_or(|now| now.view != was.view);
        let has_moved = now.is_some_and(|now| now.day != was.day);
        let used = has_left || has_moved || was.item.is_some();
        if was.view == calendar_view::ID.key() && is_whole && used {
            calendar_view::looked_at(self);
        }
        let slack = slack_view::ID.key();
        let shows = |v: &Viewing| v.views().any(|view| view == slack);
        if shows(was) && !now.is_some_and(shows) {
            let own = self.own_views(id);
            let seen = own.map(|own| std::mem::take(&mut own.slack));
            let seen = seen.unwrap_or_default();
            // Those a filter hid, or that came since, are still new.
            let all = self.view_now(slack).map(|v| messages_of(&v));
            let all = all.unwrap_or_default();
            let has_seen_all = !all.is_empty() && all.iter().all(|m| seen.contains_key(&m.id));
            let only = (!has_seen_all).then(|| seen.into_values().collect());
            self.with(|p: &mut crate::day::Day, ctx| p.slack_left(ctx, only));
        }
        // Its thread is no longer beside the list.
        if was.is_slack_alone() && !now.is_some_and(Viewing::is_slack_alone) {
            self.part_mut::<crate::day::Day>().slack_pane_shows(None);
        }
    }

    /// A client that went away shows no thread any more.
    pub(in crate::mux) fn own_views_gone(&mut self, client: &Client) {
        let own = client.native.as_ref().map(|n| &n.own_views);
        let was = own.and_then(|own| own.viewing.as_ref());
        if was.is_some_and(Viewing::is_slack_alone) {
            self.part_mut::<crate::day::Day>().slack_pane_shows(None);
        }
    }

    /// Keeps which of Slack's messages a client that shows its view has
    /// shown.
    fn slack_shown(&mut self, id: ClientId) {
        let own = self.own_views(id);
        let Some(now) = own.and_then(|own| own.viewing.clone()) else {
            return;
        };
        let slack = slack_view::ID.key();
        if !now.views().any(|view| view == slack) {
            return;
        }
        // Which section it opened on is still to be said, or its filter leaves
        // nothing: no thread shows either way.
        if now.is_slack_alone() && now.item.is_none() {
            self.part_mut::<crate::day::Day>().slack_pane_shows(None);
            return;
        }
        let Some(view) = self.view_now(slack) else {
            return;
        };
        let shown = messages_of(&self.as_shown(id, &view, None));
        if let Some(own) = self.own_views(id) {
            own.slack
                .extend(shown.into_iter().map(|m| (m.id.clone(), m)));
        }
        if !now.is_slack_alone() {
            return;
        }
        self.slack_faces(&slack_board::people(&view, None));
        if !settings::is_on(settings::Key::SLACK_THREADS) {
            return;
        }
        // Its thread beside the list, kept read as a terminal's is.
        let mut rows = view.data.items.iter();
        let chosen = rows.find(|i| Some(&i.id) == now.item.as_ref());
        self.with(|p: &mut crate::day::Day, ctx| {
            p.slack_pane_shows(chosen);
            p.slack_extras(ctx, chosen, false);
        });
    }

    /// A client an upgrade handed over is still on the view it had in
    /// front, which its session's trail comes without: no visit.
    pub(in crate::mux) fn own_place_taken_up(&mut self, id: ClientId) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let Some((view, left)) = c.own_place().cloned() else {
            return;
        };
        c.trail_view = Some(view.clone());
        if let Some(n) = c.native.as_mut() {
            n.own.trail.set_view(Some(view.clone()));
            n.own.trail.keep_left(&view, Some(left));
        }
    }

    /// The views that stay while shown with nothing in them
    /// (`MissionView::stays_while_shown`), of those the clients show.
    pub(in crate::mux) fn own_views_staying(&self) -> Vec<ViewId> {
        let natives = self.clients.values().filter_map(|c| c.native.as_ref());
        natives
            .filter_map(|n| n.own_views.viewing.as_ref())
            .flat_map(Viewing::views)
            .filter_map(own_of)
            .filter(|own| own.stays_while_shown())
            .map(|own| own.id())
            .collect()
    }

    /// What the client has in front now: a view is a place of its session's
    /// while it is, and going to one asks its source again.
    pub(super) fn native_viewing(&mut self, id: ClientId, now: Option<Viewing>) {
        let Some(own) = self.own_views(id) else {
            return;
        };
        if own.viewing == now {
            return;
        }
        let was = std::mem::replace(&mut own.viewing, now.clone());
        // The menu bar's commands are of what is in front.
        if now.is_some() != was.is_some()
            && let Some(c) = self.clients.get_mut(&id)
        {
            c.dirty = true;
        }
        if let Some(was) = &was {
            self.left_own_views(id, was, now.as_ref());
        }
        let had: Vec<&str> = was.iter().flat_map(Viewing::views).collect();
        let shows = now.iter().flat_map(Viewing::views);
        for view in shows.filter(|v| !had.contains(v)).filter_map(own_of) {
            view.came_to(self);
        }
        if let Some(now) = &now
            && was.is_none_or(|was| was.view != now.view)
        {
            let title = own_of(&now.view).map_or("Tabs", |own| own.title());
            self.part_mut::<crate::usage::Usage>().count_view(title);
        }
        self.slack_shown(id);
        self.own_calendar_notes();
        self.work_map_shown(id);
        let place = now.map(|now| {
            let (item, occurrence) = now.item.as_deref().map(history::item_of).unzip();
            let left = Left {
                item: item.map(str::to_string),
                occurrence: occurrence.flatten(),
                filter: now.filter,
                ..Left::default()
            };
            (self.slug_of_key(&now.view), left)
        });
        if let Some(own) = self.own_views(id) {
            own.place = place;
        }
        self.trail_sync(id);
    }

    /// Takes a key typed over a view the client draws, whose own keys never
    /// come; whether there is one. A box over it has each first
    /// (`boxes_or_own_view`).
    pub(super) fn own_views_take(&mut self, id: ClientId, key: Key) -> bool {
        let is_the_views = self.own_view_in_front(id).is_some() && !self.has_box_in_sight(id);
        if is_the_views {
            self.own_view_key(id, key);
        }
        is_the_views
    }

    /// Whether a box is over the view a client draws, where the pictures
    /// beside a pane or over it are out of sight.
    fn has_box_in_sight(&self, id: ClientId) -> bool {
        let top = self.clients.get(&id).and_then(|c| c.overlays.main().last());
        top.is_some_and(|l| {
            let top = l.overlay.as_any();
            !top.is::<Pictures>() && !top.is::<Picture>()
        })
    }

    /// Does what one of the workspace's keys does over a view the client
    /// draws; any other does nothing.
    fn own_view_key(&mut self, id: ClientId, key: Key) {
        let bound = self.bindings.root.get(&key).cloned();
        match bound {
            Some(Action::SelectTab(n)) => {
                self.close_own_views(id);
                self.is_going_to_tab();
                self.select_tab_key(id, n);
                self.leaves_own_view(id);
            }
            Some(a @ (Action::TabBack | Action::TabForward | Action::LastTab)) => self.act(id, a),
            Some(a @ (Action::MissionControl | Action::Palette)) => self.act(id, a),
            // The Reopen view says it reopens the last closed tab from
            // anywhere; with none to go to, the view stays.
            Some(a @ Action::ReopenLastTab) => {
                let shown = |server: &Server| {
                    let client = server.clients.get(&id);
                    client.and_then(|c| server.front_tab(c))
                };
                let was = shown(self);
                self.act(id, a);
                if shown(self) != was && self.close_own_views(id) {
                    self.leaves_own_view(id);
                }
            }
            Some(a) if a == Action::part(NOTIFICATIONS) => {
                self.part_mut::<crate::usage::Usage>()
                    .count_key(&key.notation());
                self.shut_own_views(id);
                self.leaves_own_view(id);
                self.act(id, a);
                // In the sidebar, rather than a view here.
                #[cfg(feature = "coordinator")]
                if self.own_view_in_front(id).is_none() {
                    self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.unfocus(ctx, id));
                }
            }
            _ => {}
        }
    }

    /// Does what a workspace key is bound to, which takes the keys from the
    /// coordinator, unless it opened a view the client draws: that closes
    /// back to where they were.
    pub(in crate::mux) fn act_on_key(&mut self, id: ClientId, action: Action) {
        #[cfg(feature = "coordinator")]
        let had_keys = {
            use crate::coordinator::Coordinator;
            let had_keys = self.part::<Coordinator>().focused(id);
            self.with(|c: &mut Coordinator, ctx| c.action(ctx, id, &action));
            had_keys && !self.part::<Coordinator>().focused(id)
        };
        match action {
            Action::SelectTab(n) => self.select_tab_key(id, n),
            action => self.act(id, action),
        }
        #[cfg(feature = "coordinator")]
        if had_keys && self.own_view_in_front(id).is_some() {
            self.with(|c: &mut crate::coordinator::Coordinator, ctx| c.focus(ctx, id));
        }
    }

    /// `overlay_input`, but that over a view the client draws a key no box took
    /// is the view's, and a paste goes nowhere: the pane under it is out of
    /// sight, and so are the pictures beside it or over it, which stay as they
    /// are.
    pub(in crate::mux) fn boxes_or_own_view(&mut self, id: ClientId, parsed: Parsed) -> Handed {
        let is_typed = matches!(parsed.input, Input::Key(_) | Input::Paste(_));
        let is_over_view = is_typed && self.own_view_in_front(id).is_some();
        if is_over_view && !self.has_box_in_sight(id) {
            return Handed::Took { only_itself: true };
        }
        match self.overlay_input(id, parsed) {
            Handed::Left(left) | Handed::Held(left) if is_over_view => {
                if let Input::Key(key) = left.input {
                    self.own_view_key(id, key);
                }
                Handed::Took { only_itself: false }
            }
            handed => handed,
        }
    }

    /// The session is on its tab again, where going to it changed nothing.
    pub(crate) fn leaves_own_view(&mut self, id: ClientId) {
        if let Some(session) = self.clients.get(&id).map(|c| c.session.clone()) {
            self.trail_view_is(&session, None, false);
        }
    }

    /// One view, when it is on; one that stays while shown too, which opens
    /// with nothing in it. No other view is read, since a part may close or
    /// open mission control as it runs, when its own view can't be.
    pub(in crate::mux) fn view_now(&mut self, key: &str) -> Option<View> {
        let Some(own) = own_of(key) else {
            return self.plugins_view(|v| v.key() == key);
        };
        let kept = [own.id()];
        let asking = mission_view::Asking {
            picker: false,
            kept: &kept,
            look: &NoticeLook::every(usize::MAX),
            landing: Default::default(),
            work_map: Default::default(),
        };
        let mut data = own.data(self, &asking)?;
        if own.id() == slack_view::ID {
            let threads = settings::is_on(settings::Key::SLACK_THREADS);
            slack_board::in_order(&mut data.items, threads);
        }
        Some(View {
            id: own.id(),
            title: own.title().to_string(),
            loaded: views::loaded(&data),
            data,
        })
    }

    fn plugins_view(&self, is_it: impl Fn(&View) -> bool) -> Option<View> {
        let plugins = self.part::<crate::usage::Usage>().plugin_views();
        let views = plugins.into_iter().map(|p| View {
            id: ViewId::plugin(&p.name),
            title: p.title,
            data: p.data,
            loaded: p.loaded,
        });
        views.into_iter().find(is_it)
    }

    fn key_of_slug(&mut self, slug: &str) -> String {
        let mut all = mission_view::all().iter();
        let shown = match all.find(|own| own.id().slug() == slug) {
            Some(own) => self.view_now(own.id().key()),
            None => self.plugins_view(|v| v.slug() == slug),
        };
        shown.map_or_else(|| TABS.to_string(), |v| v.key())
    }

    /// A plugin's view is named by what it answers, so it is looked for
    /// among those shown.
    fn slug_of_key(&mut self, key: &str) -> String {
        if let Some(own) = own_of(key) {
            return own.id().slug();
        }
        let shown = self.plugins_view(|v| v.key() == key);
        shown.map_or_else(|| key.to_string(), |v| v.slug())
    }

    /// The row of a view that stands for an item, by the id the client has
    /// it by: a Slack message's is its thread's.
    fn stands_for(&mut self, view: &str, item: &str, occurrence: Option<i64>) -> String {
        let shown = self.view_now(view);
        let items = shown.map(|v| v.data.items).unwrap_or_default();
        let is_it = |i: &&Item| own_of(view).map_or(i.id == item, |own| own.stands_for(i, item));
        let same = |i: &&Item| is_it(i) && history::occurrence_of(i) == occurrence;
        let row = items.iter().find(same).or_else(|| items.iter().find(is_it));
        row.map_or_else(|| item.to_string(), history::own_id)
    }
}

/// The messages a Slack view's rows stand for.
fn messages_of(view: &View) -> Vec<Item> {
    let rows = view.data.items.iter().filter(|i| !views::is_header(i));
    rows.flat_map(slack_board::members).collect()
}

impl Viewing {
    fn is_slack_alone(&self) -> bool {
        self.view == slack_view::ID.key() && self.others.is_empty()
    }

    /// The views shown, the one in front first.
    fn views(&self) -> impl Iterator<Item = &str> {
        let others = self.others.iter().map(String::as_str);
        std::iter::once(self.view.as_str()).chain(others)
    }
}

/// A view but a plugin's, by its key.
fn own_of(key: &str) -> Option<&'static dyn MissionView> {
    let mut all = mission_view::all().iter().copied();
    all.find(|own| own.id().key() == key)
}

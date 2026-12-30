//! What a native client has in front, which is its own: the tab, the pane
//! with the keys and the places it visited, whatever its session has in front
//! in a terminal.
//!
//! Everything a key, a command or a box does is written for the session's tab
//! in front and that tab's active pane, so while something of a native
//! client's is done, or its boxes are drawn, the session wears the client's
//! (`in_guise`): the client's tab as its current one, its pane as the active
//! one, its trail. Afterwards the session's own are put back, and the client
//! is told what came of it: the tab or the pane it would have moved to
//! (`ToNative::Go`), and each pane opened and where (`ToNative::Show`). What
//! changes for everyone meanwhile (a pane split, a tab closed) stays changed.
//! Whatever asks what a terminal shows in the meantime asks `shared_tab` and
//! `shared_pane`.
//!
//! What a command goes on to do later (a lookup's answer, a timer) comes back
//! as an event of the client's own (`Event::As`), since the server's queue is
//! the client's too while the guise is worn, so it is done in the guise again.
//!
//! A command that only arranges the client's screen is no change to the
//! session's: it is sent to the client by its name (`is_the_apps`).

use tokio::sync::mpsc;

use super::wire::{On, Place, ToNative};
use crate::extras::commands::{
    DEFAULT_WIDTH, SIDEBAR_ALL, SIDEBAR_DEFAULT_WIDTH, SIDEBAR_REPO, SIDEBAR_SELECT, TAKE_PANE_OFF,
};
use crate::mux::keys::Action;
use crate::mux::proto::ServerMsg;
use crate::mux::server::{Client, ClientId, Event, Server, Session, Tab};
use crate::mux::trail::Trail;
use crate::mux::{Direction, PaneId, TabId};

/// What the session and the tab have of their own, while a client's stands in
/// for it.
pub(crate) struct Guise {
    client: ClientId,
    session: String,
    current: TabId,
    last: Option<TabId>,
    trail: Trail,
    /// The client's tab, as it was put on, with its pane, and whether that
    /// one is the pane it said rather than one standing for it.
    on: (TabId, PaneId),
    is_its_own: bool,
    active: Seat,
    last_pane: Option<Seat>,
    zoomed: bool,
    /// The tab of another session, and the pane of another tab, it is to go
    /// to.
    other_tab: Option<TabId>,
    other_pane: Option<PaneId>,
    /// Whether it is to have a pane named to it.
    is_sent: bool,
    /// Whether its mission control closed, and whether it went to a tab: with
    /// both, the tab has the keys, the one it was over as well.
    left_own_view: bool,
    went_to_tab: bool,
    /// Whether the client's tab is to be laid out again as it is the
    /// session's again.
    lays_out: bool,
    shows: Vec<ToNative>,
    tx: Option<mpsc::UnboundedSender<Event>>,
}

/// A pane, and the one it stands in for, which has its place back once the
/// tool it is has closed.
#[derive(Clone, Copy)]
struct Seat {
    pane: PaneId,
    parks: Option<PaneId>,
}

/// A native client's own of what a session keeps for its terminals.
#[derive(Default)]
pub(super) struct Own {
    pub on: Option<On>,
    pub last: Option<TabId>,
    pub trail: Trail,
    /// The pane it last had the keys in, in each tab, or named as the one in
    /// front: what is done to a pane while its sidebar has them is done to
    /// that one.
    pub panes: Vec<On>,
    /// Where what it starts sends its events.
    queue: Option<mpsc::UnboundedSender<Event>>,
}

impl Own {
    pub fn taken_up(handed: &super::Handed) -> Own {
        Own {
            on: handed.on,
            last: handed.last,
            trail: handed.trail.clone(),
            panes: handed.panes.clone(),
            queue: None,
        }
    }
}

/// What a native client is told for the restart's steps.
const RESTART_STEPS: &str = "restart-steps";

/// Whether a command only moves around or arranges a client's panes and its
/// sidebar, which a native client does itself.
pub(crate) fn is_the_apps(action: &Action) -> bool {
    match action {
        Action::SelectPane(_)
        | Action::NextPane
        | Action::LastPane
        | Action::Zoom
        | Action::Resize(..)
        | Action::CopyMode
        | Action::FocusSidebar
        | Action::ToggleSidebar => true,
        Action::Part(name) => [
            DEFAULT_WIDTH,
            SIDEBAR_ALL,
            SIDEBAR_DEFAULT_WIDTH,
            SIDEBAR_REPO,
            SIDEBAR_SELECT,
            TAKE_PANE_OFF,
            crate::diff::commands::TOOL_BESIDE,
            crate::diff::commands::TOOL_ALONE,
        ]
        .contains(&name.as_str()),
        _ => false,
    }
}

impl Server {
    /// Does something of a client's: for a native one, with what it has in
    /// front standing in for its session's.
    pub(crate) fn in_guise<R>(&mut self, id: ClientId, f: impl FnOnce(&mut Server) -> R) -> R {
        if self.guise.is_some() || !self.put_on(id) {
            return f(self);
        }
        let done = f(self);
        self.take_off();
        done
    }

    fn put_on(&mut self, id: ClientId) -> bool {
        let native = self.clients.get(&id).and_then(|c| c.native.as_ref());
        let Some(own) = native.map(|n| &n.own) else {
            return false;
        };
        let Some(on) = own.on else {
            return false;
        };
        let had = own.panes.iter().find(|had| had.tab == on.tab);
        let had = had.and_then(|had| had.pane);
        let Some(session) = self.session_of_tab(on.tab).map(|s| s.name.clone()) else {
            return false;
        };
        let is_there = |p: &PaneId| self.panes.get(p).is_some_and(|slot| slot.tab == on.tab);
        let its_pane = on.pane.filter(is_there);
        // With none said, the one it had the keys in, else one it shows,
        // before the terminals'.
        let standing = had.filter(is_there).or_else(|| {
            let t = self.tabs.get(&on.tab)?;
            let panes = std::iter::once(t.active).chain(t.layout.panes());
            panes.into_iter().find(|p| self.app_shows(*p))
        });
        let queue = self.own_queue(id);
        let Some(tab) = self.tabs.get(&on.tab) else {
            return false;
        };
        let zoomed = tab.zoomed;
        let seat = |pane| Seat {
            pane,
            parks: self.parked_of(pane),
        };
        let (active, last_pane) = (seat(tab.active), tab.last_pane.map(seat));
        let pane = its_pane.or(standing).unwrap_or(active.pane);
        if let Some(tab) = self.tabs.get_mut(&on.tab) {
            tab.active = pane;
        }
        let Some(c) = self.clients.get_mut(&id) else {
            return false;
        };
        c.session.clone_from(&session);
        let own = c.native.as_mut().map(|n| &mut n.own);
        let (own_last, own_trail) = own
            .map(|own| (own.last, std::mem::take(&mut own.trail)))
            .unwrap_or_default();
        let s = self
            .session_mut(&session)
            .expect("a tab's session is there");
        let current = std::mem::replace(&mut s.current, on.tab);
        let own_last = own_last.filter(|t| s.tabs.contains(t));
        let last = std::mem::replace(&mut s.last, own_last);
        let trail = std::mem::replace(&mut s.trail, own_trail);
        let tx = queue.map(|own| std::mem::replace(&mut self.tx, own));
        self.guise = Some(Guise {
            client: id,
            session,
            current,
            last,
            trail,
            on: (on.tab, pane),
            is_its_own: its_pane.is_some(),
            active,
            last_pane,
            zoomed,
            other_tab: None,
            other_pane: None,
            is_sent: false,
            left_own_view: false,
            went_to_tab: false,
            lays_out: false,
            shows: Vec::new(),
            tx,
        });
        true
    }

    /// A native client's own queue: what goes on it comes to the server as
    /// the client's (`Event::As`).
    fn own_queue(&mut self, id: ClientId) -> Option<mpsc::UnboundedSender<Event>> {
        let runtime = tokio::runtime::Handle::try_current().ok()?;
        let to = self.tx.clone();
        let own = &mut self.clients.get_mut(&id)?.native.as_mut()?.own;
        let queue = own.queue.get_or_insert_with(|| {
            let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
            runtime.spawn(async move {
                while let Some(event) = rx.recv().await {
                    // The frontends' own are nobody's doing.
                    let frontends = std::any::TypeId::of::<crate::mux::frontends::Frontends>();
                    let event = match event {
                        Event::Part(part, _) if part == frontends => event,
                        event => Event::As(id, Box::new(event)),
                    };
                    if to.send(event).is_err() {
                        break;
                    }
                }
            });
            tx
        });
        Some(queue.clone())
    }

    /// Puts the session's own back, and tells the client where it went.
    fn take_off(&mut self) {
        let Some(g) = self.guise.take() else {
            return;
        };
        if let Some(tx) = g.tx {
            self.tx = tx;
        }
        let (tab, before) = g.on;
        let now_on = self.tabs.get(&tab).map(|t| t.active);
        let shown_there = self
            .clients
            .get(&g.client)
            .map(|c| c.session.clone())
            .filter(|session| *session != g.session)
            .and_then(|session| self.session(&session))
            .map(|s| s.current);
        let mut went = None;
        let mut came_to = None;
        if let Some(s) = self.session_mut(&g.session) {
            went = Some(s.current);
            let own = (s.last.take(), std::mem::take(&mut s.trail));
            // One closed meanwhile leaves the session where closing it from a
            // terminal would.
            s.current = g.current;
            if !s.tabs.contains(&s.current) {
                let last = g.last.filter(|t| s.tabs.contains(t));
                s.current = last.unwrap_or(s.tabs[0]);
                came_to = Some(s.current);
            }
            s.last = g.last.filter(|t| s.tabs.contains(t) && *t != s.current);
            s.trail = g.trail;
            if let Some(n) = self.native_mut(g.client) {
                (n.own.last, n.own.trail) = own;
            }
        }
        self.active_again(tab, g.active, g.last_pane, g.zoomed);
        if g.lays_out {
            self.relayout(tab);
        }
        if let Some(tab) = came_to {
            self.tab_came(&g.session, tab);
        }
        for said in g.shows {
            self.tell_native(g.client, said);
        }
        let Some(front) = g.other_tab.or(shown_there).or(went) else {
            return;
        };
        let pane = if front == tab {
            now_on
        } else {
            g.other_pane
                .filter(|p| self.panes.get(p).is_some_and(|slot| slot.tab == front))
        };
        // What it shows once its own has closed is for it to say.
        let has_closed = !g.is_sent && !self.panes.contains_key(&before);
        // The one standing for none it named is news to it when gone to.
        let has_it = pane == Some(before) && (g.is_its_own || !g.is_sent);
        if front == tab && (has_it || has_closed) {
            if g.left_own_view && g.went_to_tab {
                let said = ToNative::Go { tab, pane: None };
                self.tell_native(g.client, said);
            }
            return;
        }
        self.front_moves(g.client, On { tab: front, pane }, true);
        let said = ToNative::Go { tab: front, pane };
        self.tell_native(g.client, said);
    }

    /// Gives a tab its own active pane again, or what stands for it now.
    fn active_again(&mut self, tab: TabId, active: Seat, last_pane: Option<Seat>, zoomed: bool) {
        let Some(t) = self.tabs.get(&tab) else {
            return;
        };
        let is_in = |p: &PaneId| t.layout.contains(*p);
        let now = |was: Seat| {
            let tool = self.in_front_of(was.pane);
            let all = [Some(was.pane), tool, was.parks];
            all.into_iter().flatten().find(is_in)
        };
        let last_pane = last_pane.and_then(now);
        let stands = now(active)
            .or(last_pane)
            .or(Some(t.active).filter(is_in))
            .unwrap_or_else(|| t.layout.panes()[0]);
        if let Some(t) = self.tabs.get_mut(&tab) {
            t.last_pane = last_pane.filter(|p| *p != stands);
            t.active = stands;
            t.zoomed = zoomed && stands == active.pane;
        }
    }

    /// The client a command run in a pane is the doing of, which shows what
    /// it opens: the one used last, a native one's only from the pane it has
    /// the keys in, or run by the app itself, in none.
    pub(in crate::mux) fn commands_client(&self, pane: Option<&str>) -> Option<ClientId> {
        let id = self.latest_client()?;
        let its = self.clients.get(&id)?.native.as_ref();
        let its = its.and_then(|n| n.own.on).and_then(|on| on.pane);
        pane.is_none_or(|p| p.parse().ok() == its).then_some(id)
    }

    fn native_mut(&mut self, id: ClientId) -> Option<&mut super::Native> {
        self.clients.get_mut(&id)?.native.as_mut()
    }

    pub(super) fn tell_native(&self, id: ClientId, said: ToNative) {
        if let Some(c) = self.clients.get(&id).filter(|c| c.native.is_some()) {
            let _ = c.tx.send(ServerMsg::Native(said));
        }
    }

    /// The pane a client's keys reach: none while the app's sidebar has
    /// them, though a command given there is for its tab's (`current_pane`).
    pub(crate) fn typed_pane(&self, id: ClientId) -> Option<PaneId> {
        self.current_pane(id).filter(|_| !self.names_no_pane(id))
    }

    /// Whether the pane a client named for what is done now is none it can be
    /// done in: one closed since, or none of its tab's on its screen.
    pub(crate) fn names_no_pane(&self, id: ClientId) -> bool {
        self.guise.as_ref().is_some_and(|g| {
            let is_there_still = self.tabs.get(&g.on.0).is_some_and(|t| t.active == g.on.1);
            let tab = self.session(&g.session).map(|s| s.current);
            g.client == id && !g.is_its_own && is_there_still && tab == Some(g.on.0)
        })
    }

    /// A native client has this in front from now on: the pane it left and
    /// the one it came to hear of the focus.
    pub(super) fn front_is(&mut self, id: ClientId, on: On) {
        self.front_moves(id, on, false);
    }

    /// `moved` where the server is what moved it.
    fn front_moves(&mut self, id: ClientId, on: On, moved: bool) {
        let session = self.session_of_tab(on.tab).map(|s| s.name.clone());
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let Some(n) = c.native.as_mut() else {
            return;
        };
        let is_behind = n.behind;
        let was = n.own.on.replace(on);
        if was == Some(on) {
            return;
        }
        if on.pane.is_some() {
            n.own.panes.retain(|had| had.tab != on.tab);
            n.own.panes.push(on);
        }
        // The tab it was on is one to go back to, unless where it goes now
        // was the server's doing, which has kept it.
        if let Some(left) = was.map(|w| w.tab).filter(|left| *left != on.tab)
            && !moved
        {
            n.own.last = Some(left);
            let here = n.own.trail.here(left);
            n.own.trail.visited_now(here);
            n.own.trail.set_view(None);
        }
        c.dirty = true;
        if let Some(session) = session {
            c.session = session;
        }
        if let Some(pane) = on.pane {
            self.beside_gone_into(on.tab, pane);
        }
        let left = was.and_then(|was| was.pane);
        if left == on.pane || is_behind {
            return;
        }
        for (pane, has) in [(left, false), (on.pane, true)] {
            if let Some(pane) = pane {
                self.send_focus(pane, has);
            }
        }
        if was.is_none_or(|was| was.tab != on.tab) {
            self.beside_shown(on.tab);
        }
    }

    // ── What is done in the guise ───────────────────────────────────────────

    /// The client what is done now is the doing of, a native one.
    pub(super) fn guise_of(&self) -> Option<ClientId> {
        self.guise.as_ref().map(|g| g.client)
    }

    pub(crate) fn is_in_guise(&self) -> bool {
        self.guise.is_some()
    }

    /// Whether this isn't the tab the app has in front, for what is done as
    /// the app.
    pub(crate) fn goes_to_another_tab(&self, tab: TabId) -> bool {
        self.guise.as_ref().is_some_and(|g| g.on.0 != tab)
    }

    /// The tab in front in a client's session, or the one of another session
    /// it went to while this is done as it, which leaves that session on its
    /// own.
    pub(in crate::mux) fn tab_gone_to(&self, id: ClientId, session: &str) -> Option<TabId> {
        let g = self.guise.as_ref().filter(|g| g.client == id);
        let gone_to = g.and_then(|g| g.other_tab);
        gone_to.or_else(|| Some(self.session(session)?.current))
    }

    /// The pane that stands for a client's in a tab it went to while this is
    /// done as it: the one it went to there, else the one it last had the
    /// keys in, else the tab's Claude or its first, as the app shows a tab it never
    /// has.
    pub(in crate::mux) fn pane_gone_to(&self, id: ClientId, tab: TabId) -> Option<PaneId> {
        let g = self.guise.as_ref();
        let g = g.filter(|g| g.client == id && g.on.0 != tab)?;
        let own = &self.clients.get(&id)?.native.as_ref()?.own;
        let had = own.panes.iter().find(|had| had.tab == tab);
        let is_there = |p: &PaneId| self.panes.get(p).is_some_and(|slot| slot.tab == tab);
        let gone_to = g.other_pane.filter(is_there);
        let had = gone_to.or(had.and_then(|had| had.pane).filter(is_there));
        had.or_else(|| self.tab_claude_pane(tab))
            .or_else(|| self.tabs.get(&tab)?.layout.panes().first().copied())
    }

    /// Whether what is done as the app is while its sidebar has the
    /// keys, in no pane.
    pub(crate) fn is_in_the_apps_list(&self) -> bool {
        self.guise.as_ref().is_some_and(|g| !g.is_its_own)
    }

    /// `select_tab_as` in the guise, where only the client moves: whether it
    /// was.
    pub(in crate::mux) fn goes_to_tab(
        &mut self,
        session: &str,
        tab: TabId,
        stepping: bool,
    ) -> bool {
        let Some(g) = self.guise.as_mut() else {
            return false;
        };
        if g.session != session {
            g.other_tab = Some(tab);
            return true;
        }
        g.other_tab = None;
        g.went_to_tab = true;
        if let Some(s) = self.session_mut(session)
            && s.current != tab
            && s.tabs.contains(&tab)
        {
            s.last = Some(s.current);
            if !stepping {
                s.trail.visited_now(s.trail.here(s.current));
            }
            s.trail.set_view(None);
            s.current = tab;
            self.forget_coming_everywhere();
        }
        self.refresh_name(tab);
        true
    }

    /// The client's mission control has closed, for something else.
    pub(super) fn has_left_own_view(&mut self, id: ClientId) {
        if let Some(g) = self.guise.as_mut().filter(|g| g.client == id) {
            g.left_own_view = true;
        }
    }

    /// A tab's number is being typed, which may go to it only later.
    pub(super) fn is_going_to_tab(&mut self) {
        if let Some(g) = self.guise.as_mut() {
            g.went_to_tab = true;
        }
    }

    /// `focus_pane` in the guise, for a pane of `tab`: whether it was.
    pub(in crate::mux) fn goes_to_pane(&mut self, tab: TabId, pane: PaneId) -> bool {
        let Some(g) = self.guise.as_mut() else {
            return false;
        };
        // A view opened beside a pane leaves the pane its tab's active one,
        // and the client where it is.
        g.is_sent |= !self.opening_beside;
        if g.on.0 == tab || self.opening_beside {
            if let Some(t) = self.tabs.get_mut(&tab) {
                t.active = pane;
            }
        } else {
            g.other_pane = Some(pane);
        }
        if !self.opening_beside
            && let Some(session) = self.session_of_tab(tab).map(|s| s.name.clone())
        {
            self.goes_to_tab(&session, tab, false);
        }
        true
    }

    /// A pane was opened in a tab: the client whose doing it was shows it,
    /// and the app the view a new tab opens beside its pane by itself.
    pub(crate) fn pane_opened(&mut self, tab: TabId, pane: PaneId, place: Place) {
        if let Some(g) = self.guise.as_mut() {
            g.shows.push(ToNative::Show { tab, pane, place });
            let client = g.client;
            self.takes_views_place(client, tab, place);
        } else if self.opening_its_own {
            let ids: Vec<ClientId> = self.clients.keys().copied().collect();
            for id in ids {
                self.tell_native(id, ToNative::Show { tab, pane, place });
                self.takes_views_place(id, tab, place);
            }
        }
    }

    /// Has a native client go to words in a pane's rows: whether it is one.
    pub(crate) fn finds_itself(&mut self, id: ClientId, pane: PaneId, words: &str) -> bool {
        if !self.clients.get(&id).is_some_and(|c| c.native.is_some()) {
            return false;
        }
        let words = words.to_string();
        self.tell_native(id, ToNative::Find { pane, words });
        true
    }

    /// Whether the app shows a parked pane beside the tool in its place, for
    /// what is done as the app.
    pub(crate) fn is_beside_in_the_app(&self, pane: PaneId) -> bool {
        self.is_in_guise() && self.parked(pane) && self.app_shows(pane)
    }

    /// Puts a pane the app has off its screen on it, for what is done as the
    /// app, whose key for a view opens one it can't see rather than closing
    /// it. Whether it did.
    pub(crate) fn comes_to_the_app(&mut self, pane: PaneId) -> bool {
        let comes = self.is_off_the_app(pane);
        if comes {
            self.focus_pane(pane);
        }
        comes
    }

    pub(crate) fn is_off_the_app(&self, pane: PaneId) -> bool {
        // The one it says it has the keys in is there before its size is told.
        let is_typed_in = |g: &Guise| g.is_its_own && g.on.1 == pane;
        let is_there = |g| is_typed_in(g) || self.app_shows(pane);
        self.guise.as_ref().is_some_and(|g| !is_there(g))
    }

    pub(crate) fn shows_again(&mut self, id: ClientId, pane: PaneId) -> bool {
        let was_under = self.uncover(id, pane);
        self.comes_to_the_app(pane) || was_under
    }

    /// Whether a tab's panes are laid out only once the session has its own
    /// back.
    pub(in crate::mux) fn lays_out_later(&mut self, tab: TabId) -> bool {
        match self.guise.as_mut() {
            Some(g) if g.on.0 == tab => {
                g.lays_out = true;
                true
            }
            _ => false,
        }
    }

    /// Moves to the pane on a side for the client whose doing it is, which
    /// knows what is beside it: whether it was one.
    pub(in crate::mux) fn moves_toward(&mut self, dir: Direction) -> bool {
        let Some(client) = self.guise.as_ref().map(|g| g.client) else {
            return false;
        };
        let name = Action::SelectPane(dir).name();
        self.tell_native(client, ToNative::Do(name));
        true
    }

    /// Has a native client do a command that arranges its own screen:
    /// whether it was one.
    pub(in crate::mux) fn app_does(&mut self, id: ClientId, action: &Action) -> bool {
        // Which row its sidebar has chosen, the app alone knows.
        let is_of_a_row = matches!(
            action,
            Action::CloseHere | Action::TogglePin | Action::CopyReply
        );
        let is_its_own =
            self.is_native(id) && (is_the_apps(action) || (is_of_a_row && self.names_no_pane(id)));
        if is_its_own {
            self.tell_native(id, ToNative::Do(action.name()));
        }
        is_its_own
    }

    /// Has a native client show the restart's steps beside its own sidebar's
    /// row, or take them away again: whether it is one.
    pub(in crate::mux) fn app_shows_steps(&mut self, id: ClientId) -> bool {
        let is_native = self.is_native(id);
        if is_native {
            self.tell_native(id, ToNative::Do(RESTART_STEPS.into()));
        }
        is_native
    }

    /// "Hide the restart's progress": a client's steps box closes, and the
    /// macOS app takes its row away too.
    pub(in crate::mux) fn build_row_hide(&mut self, id: ClientId) {
        self.build_steps_hide(id);
        self.tell_native(id, ToNative::Do(Action::HideBuildRow.name()));
    }

    /// A command of a row of a native client's sidebar: a tab closes
    /// after asking, as from the sidebar, the list keeping the keys.
    pub(super) fn does_listed(&mut self, id: ClientId, on: On, name: &str) {
        let is_in_front = self.clients.get(&id).and_then(|c| self.front_tab(c)) == Some(on.tab);
        let closed = move |server: &mut Server| {
            // Once it has gone to the tab it comes to.
            let tx = server.clients.get(&id).map(|c| c.tx.clone());
            if let Some(tx) = tx.filter(|_| is_in_front) {
                let list = crate::extras::commands::SIDEBAR_SELECT.to_string();
                let _ = server.tx.send(Event::Run(Box::new(move |_| {
                    let _ = tx.send(ServerMsg::Native(ToNative::Do(list)));
                })));
            }
        };
        match (Action::parse(name), on.pane) {
            (Some(Action::CloseHere), Some(pane)) => self.close_here_then(id, pane, closed),
            (Some(Action::CloseHere), None) => self.close_tab_from_key_then(id, on.tab, closed),
            (Some(Action::TogglePin), _) => self.toggle_pin(on.tab),
            (Some(Action::CopyReply), _) => self.copy_reply(id, on.tab),
            _ => {}
        }
    }

    /// A tab has closed: no client goes back to it.
    pub(in crate::mux) fn fronts_forget(&mut self, tab: TabId) {
        if let Some(g) = self.guise.as_mut() {
            g.trail.forget(tab);
        }
        for c in self.clients.values_mut() {
            if let Some(n) = c.native.as_mut() {
                n.own.trail.forget(tab);
                n.own.last = n.own.last.filter(|t| *t != tab);
            }
        }
    }

    // ── What the terminals have ─────────────────────────────────────────────

    /// The guise a session wears now.
    fn worn_by(&self, session: &str) -> Option<&Guise> {
        self.guise.as_ref().filter(|g| g.session == session)
    }

    /// The tab a session has in front in its terminals, the one before it
    /// and the places it visited.
    pub(crate) fn shared_places<'a>(&'a self, s: &'a Session) -> (TabId, Option<TabId>, &'a Trail) {
        match self.worn_by(&s.name) {
            Some(g) => (g.current, g.last, &g.trail),
            None => (s.current, s.last, &s.trail),
        }
    }

    pub(crate) fn shared_tab(&self, s: &Session) -> TabId {
        self.shared_places(s).0
    }

    /// The pane a tab has active in the terminals, the one before it, and
    /// whether it is zoomed.
    pub(crate) fn shared_pane(&self, t: &Tab) -> (PaneId, Option<PaneId>, bool) {
        match self.guise.as_ref().filter(|g| g.on.0 == t.id) {
            Some(g) => (g.active.pane, g.last_pane.map(|p| p.pane), g.zoomed),
            None => (t.active, t.last_pane, t.zoomed),
        }
    }

    /// The tab a client has in front.
    pub(crate) fn front_tab(&self, c: &Client) -> Option<TabId> {
        let s = self.session(&c.session)?;
        let own = c.native.as_ref().and_then(|n| n.own.on);
        let wears = self.guise.as_ref().is_some_and(|g| g.client == c.id);
        match own {
            _ if wears => Some(s.current),
            Some(on) => Some(on.tab),
            None => Some(self.shared_tab(s)),
        }
    }

    /// What a native client has in front, by its own word, unless the session
    /// wears it.
    pub(in crate::mux) fn own_front(&self, c: &Client) -> Option<On> {
        let wears = self.guise.as_ref().is_some_and(|g| g.client == c.id);
        let own = c.native.as_ref().and_then(|n| n.own.on);
        own.filter(|_| !wears)
    }
}

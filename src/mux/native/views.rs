//! A tab's PR and its ticket in a view the native client draws itself
//! (boards 251 to 253), where M-v and M-i open the PR and ticket views' panes
//! in a terminal. The client reads the PR or the ticket whole over the core
//! protocol and moves around in it by keys of its own; what is here is which
//! tabs have one open, where it goes and what the workspace's keys do with
//! it, so M-v closes the view it opened and a palette's command reaches it.
//!
//! It takes the place its pane would: the side panel beside a narrow lone
//! pane, closing what is there, else the place of the pane under it, whose
//! program goes on. It has no pane, so a terminal showing the same tab shows
//! none of it, and it goes once the pane under it does, or the panel it is in
//! is taken.
//!
//! In a pane's place it has the keys while that pane is the tab's current
//! one. Beside one, the keys are the pane's or the view's (`OpenView::keys`),
//! moved from one to the other as between two panes. While it has them, none
//! that nothing is bound to reaches the pane under it.

use std::path::Path;
use std::sync::Arc;

use image::RgbaImage;
use ratatui::layout::Rect;
use serde::{Deserialize, Serialize};
use switchboard_protocol::{PrId, TicketId, action::Target};

use super::wire::{ToNative, ViewArea, ViewSaid, Viewed};
use super::{NativeClients, NativeEvent};
use crate::mux::header;
use crate::mux::keys::Action;
use crate::mux::layout::Layout;
use crate::mux::proto::ServerMsg;
use crate::mux::server::{Client, ClientId, Event, Server};
use crate::mux::{Direction, PaneId, TabId};
use crate::notes::socket::{InFront, Listed};
use crate::remote::shown::{Shown, Why};
use crate::settings;
use crate::tickets::Ticket;
use crate::ui::palette::{Answered, Front};
use crate::views::pictures::{self, Held};

/// A view open in a tab, by the client that shows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenView {
    pub shown: Viewed,
    /// The pane it is over, or beside.
    over: PaneId,
    beside: bool,
    /// Beside a pane, whether it has the keys.
    keys: bool,
    /// What its menu can do now, by the views' names for it.
    offers: Vec<String>,
    /// What the lookups last knew of it (`Server::views_follow`), None until
    /// they know it.
    known: Option<String>,
    pictures: Vec<InView>,
    /// What they hold together, gone with the view, for the work on them to
    /// stop by.
    #[serde(skip)]
    held: Holds,
}

impl OpenView {
    /// It with this in place of what it shows, the pictures of another let
    /// go of, and those on their way stopped.
    fn showing(mut self, shown: Viewed, known: Option<String>) -> OpenView {
        if self.shown.target() != shown.target() {
            (self.pictures, self.held) = (Vec::new(), Holds::default());
        }
        OpenView {
            shown,
            known,
            ..self
        }
    }

    /// The picture of a source, or none now, in place of the one it had,
    /// whose memory is given back.
    fn put(&mut self, of: &str, picture: Option<InView>) {
        use std::sync::atomic::Ordering::Relaxed;
        let held = &self.held.0;
        for old in self.pictures.extract_if(.., |p| p.of == of) {
            let _ = held.try_update(Relaxed, Relaxed, |h| Some(h.saturating_sub(old.bytes)));
        }
        self.pictures.extend(picture);
    }
}

/// A picture in a view, whose key the client is to keep.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct InView {
    of: String,
    key: u64,
    /// What it counts for in `held`, which a restart starts over.
    #[serde(skip)]
    bytes: usize,
}

/// What a view's pictures hold, which no two views are told apart by.
#[derive(Clone, Debug, Default)]
struct Holds(Held);

impl PartialEq for Holds {
    fn eq(&self, _: &Holds) -> bool {
        true
    }
}

impl Eq for Holds {}

/// A picture a client's view asked for, had off the server's task.
pub struct Drawn {
    client: ClientId,
    tab: TabId,
    of: String,
    /// With a key made of its pixels, off the task; none for a diagram that
    /// can't be drawn.
    image: Option<(u64, Arc<RgbaImage>)>,
}

/// The most pictures got for a view at one ask.
const AT_ONE_ASK: usize = 48;

impl Viewed {
    /// The PR's or the ticket's, by the core protocol.
    fn id(&self) -> &str {
        match self {
            Viewed::Pr { pr, .. } => pr,
            Viewed::Ticket(ticket) => ticket,
        }
    }

    fn target(&self) -> Target {
        match self {
            Viewed::Pr { pr, .. } => Target::Pr {
                pr: PrId(pr.clone()),
            },
            Viewed::Ticket(ticket) => Target::Ticket {
                ticket: TicketId(ticket.clone()),
            },
        }
    }

    /// The view it is, by the name its commands start with.
    pub fn view(&self) -> &'static str {
        match self {
            Viewed::Pr { .. } => crate::views::commands::PR_VIEW,
            Viewed::Ticket(_) => crate::views::commands::TICKET_VIEW,
        }
    }
}

impl Client {
    fn view_in(&self, tab: TabId) -> Option<&OpenView> {
        self.native.as_ref()?.views.get(&tab)
    }

    /// Whether the view beside a tab's pane has the keys its pane would.
    pub(in crate::mux) fn view_beside_has_keys(&self, tab: TabId) -> bool {
        self.view_in(tab).is_some_and(|v| v.beside && v.keys)
    }

    /// The view that is what a tab shows, with `active` its current pane.
    pub(in crate::mux) fn view_shown(&self, tab: TabId, active: PaneId) -> Option<header::Shown> {
        let view = self.view_in(tab)?;
        let is_it = if view.beside {
            view.keys
        } else {
            view.over == active
        };
        is_it.then_some(match view.shown {
            Viewed::Pr { .. } => header::Shown::Pr,
            Viewed::Ticket(_) => header::Shown::Ticket,
        })
    }

    pub(crate) fn has_view_beside(&self, tab: TabId) -> bool {
        self.view_in(tab).is_some_and(|v| v.beside)
    }
}

impl Server {
    /// Opens a client's own view of a tab's PR, or of `ticket`, where a pane
    /// of it opened from `pane` would go; whether the client draws one.
    pub(crate) fn open_app_view(
        &mut self,
        id: ClientId,
        tab: TabId,
        pane: PaneId,
        ticket: Option<String>,
    ) -> bool {
        if !self.is_native(id) {
            return false;
        }
        let shown = match ticket {
            Some(ticket) => Viewed::Ticket(ticket),
            None => match self.viewed_pr(tab) {
                Some(pr) => pr,
                None => return false,
            },
        };
        self.beside_done(tab);
        // Closed in every client's, whose panel it is too.
        self.clear_beside(tab);
        let beside = self.spare_beside(tab).is_some();
        self.focus_pane(pane);
        let view = OpenView {
            shown: shown.clone(),
            over: pane,
            beside,
            keys: beside,
            offers: Vec::new(),
            known: self.view_known(tab, &shown),
            pictures: Vec::new(),
            held: Holds::default(),
        };
        self.tell_view(id, tab, Some(view));
        true
    }

    fn viewed_pr(&self, tab: TabId) -> Option<Viewed> {
        let PrId(pr) = self.frontend_pr_of(tab)?;
        Some(Viewed::Pr {
            pr,
            several: self.tab_prs(tab).len() > 1,
            own: self.tab_current_pr_elsewhere(tab).is_none(),
        })
    }

    /// Has the PR view a client has open in a tab show the PR current there
    /// now; whether it has one.
    pub(crate) fn app_view_on_current_pr(&mut self, id: ClientId, tab: TabId) -> bool {
        let open = self.clients.get(&id).and_then(|c| c.view_in(tab)).cloned();
        let Some(view) = open.filter(|v| matches!(v.shown, Viewed::Pr { .. })) else {
            return false;
        };
        let now = self.viewed_pr(tab).unwrap_or_else(|| {
            // On a branch with none, or none known yet: the one it had, with
            // nothing to do on what is checked out.
            let mut last = view.shown.clone();
            if let Viewed::Pr { several, own, .. } = &mut last {
                (*several, *own) = (false, false);
            }
            last
        });
        if now != view.shown {
            let known = self.view_known(tab, &now);
            self.tell_view(id, tab, Some(view.showing(now, known)));
        }
        true
    }

    /// What the lookups know of what a view shows, as text that differs once
    /// that does.
    fn view_known(&self, tab: TabId, shown: &Viewed) -> Option<String> {
        match shown {
            Viewed::Pr { .. } => {
                let pr = self.tab_current_pr(tab)?;
                serde_json::to_string(Shown::pr_facts(self, tab, &pr)?).ok()
            }
            Viewed::Ticket(ticket) => self.ticket_known(&Ticket::parse(ticket)?.short()),
        }
    }

    /// Has each client whose view shows what was just read into `file` take
    /// it again, however the read went: one no tab is on is in no list that
    /// would say so.
    pub(crate) fn app_views_read(&mut self, file: &Path) {
        let open = self.clients.iter().filter_map(|(id, c)| {
            let views = &c.native.as_ref()?.views;
            Some(views.iter().map(|(tab, view)| (*id, *tab, view.clone())))
        });
        let open: Vec<(ClientId, TabId, OpenView)> = open.flatten().collect();
        for (id, tab, view) in open {
            if self.is_read_into(view.shown.id(), file) {
                self.tell_view(id, tab, Some(view));
            }
        }
        self.app_views_follow(None);
    }

    /// Keeps the clients' own views on their tabs' PRs, and has what one
    /// shows read again as the lookups know something new of it, or answer
    /// (`answered`, the mark of the views they answered for) after a read
    /// that failed, as the pane views do. The client reads it whole from the
    /// copy once that has answered.
    pub(crate) fn app_views_follow(&mut self, answered: Option<&str>) {
        let open = self.clients.iter().filter_map(|(id, c)| {
            let views = &c.native.as_ref()?.views;
            Some(views.keys().map(|tab| (*id, *tab)))
        });
        let open: Vec<(ClientId, TabId)> = open.flatten().collect();
        let mut changed: Vec<Target> = Vec::new();
        for (id, tab) in open {
            self.app_view_on_current_pr(id, tab);
            let Some(view) = self.clients.get(&id).and_then(|c| c.view_in(tab)) else {
                continue;
            };
            // What is learned meanwhile the read running may not have: it is
            // new still once that answers (`app_views_read`).
            if self.read_now(view.shown.id()).is_some_and(|r| r.reading) {
                continue;
            }
            let target = view.shown.target();
            let mark = match &view.shown {
                Viewed::Pr { .. } => crate::views::PR_VIEW,
                Viewed::Ticket(_) => crate::views::TICKET_VIEW,
            };
            let known = self.view_known(tab, &view.shown);
            let is_new = known.is_some() && known != view.known;
            let is_owed = answered == Some(mark) && self.last_read_failed(&target);
            if (is_new || is_owed) && !changed.contains(&target) {
                changed.push(target);
            }
            if is_new
                && let Some(n) = self.clients.get_mut(&id).and_then(|c| c.native.as_mut())
                && let Some(view) = n.views.get_mut(&tab)
            {
                view.known = known;
            }
        }
        for target in changed {
            // Refused (its service off, it went), it stays as last read.
            let _ = self.frontend_reads_again(&target, Why::Learned);
        }
    }

    /// Has each client's ticket view open in a tab show `ticket`, the tab's
    /// now, or close with none; the clients that had one.
    pub(crate) fn app_views_on_ticket(
        &mut self,
        tab: TabId,
        ticket: Option<&str>,
    ) -> Vec<ClientId> {
        let is_ticket = |v: &&OpenView| matches!(v.shown, Viewed::Ticket(_));
        let open = self.clients.iter().filter_map(|(id, c)| {
            let view = c.view_in(tab).filter(is_ticket)?;
            Some((*id, view.clone()))
        });
        let open: Vec<(ClientId, OpenView)> = open.collect();
        let had = open.iter().map(|(client, _)| *client).collect();
        for (client, view) in open {
            let shown = ticket.map(|t| Viewed::Ticket(t.to_string()));
            let now = shown.map(|shown| {
                let known = self.view_known(tab, &shown);
                view.showing(shown, known)
            });
            self.tell_view(client, tab, now);
        }
        had
    }

    /// Closes the view a client has open in a tab, the one named or any;
    /// whether there was one.
    pub(crate) fn close_app_view(&mut self, id: ClientId, tab: TabId, named: Option<&str>) -> bool {
        let open = self.clients.get(&id).and_then(|c| c.view_in(tab));
        let is_it = open.is_some_and(|v| named.is_none_or(|n| v.shown.view() == n));
        if is_it {
            self.tell_view(id, tab, None);
        }
        is_it
    }

    /// The clients' views beside a pane give their keys to it.
    pub(in crate::mux) fn views_beside_let_go(&mut self, pane: PaneId) {
        let Some(tab) = self.panes.get(&pane).map(|s| s.tab) else {
            return;
        };
        for c in self.clients.values_mut() {
            if let Some(view) = c.native.as_mut().and_then(|n| n.views.get_mut(&tab)) {
                c.dirty |= std::mem::take(&mut view.keys);
            }
        }
    }

    /// Whether a client has a view beside a tab's pane, where the layout has
    /// none.
    pub(crate) fn app_view_beside(&self, tab: TabId) -> bool {
        self.clients.values().any(|c| c.has_view_beside(tab))
    }

    /// Whether a client's view is in this pane's place now, the pane under it.
    pub(crate) fn is_hidden(&self, id: ClientId, pane: PaneId) -> bool {
        let view = self
            .pane_tab(pane)
            .and_then(|t| self.clients.get(&id)?.view_in(t));
        // One beside it is over it in a window too narrow for both.
        view.is_some_and(|v| {
            let is_beside = v.beside
                && self
                    .pane_tab(pane)
                    .is_some_and(|t| self.spare_beside(t).is_some());
            v.over == pane && !is_beside
        })
    }

    /// Closes the view a client has in this pane's place, so the pane shows
    /// again; whether there was one. For whatever a client asks to see that
    /// is open already, which going to its pane alone would leave hidden.
    pub(crate) fn uncover(&mut self, id: ClientId, pane: PaneId) -> bool {
        // Its own tab, which may not be in front of the client yet.
        let tab = self.pane_tab(pane).filter(|_| self.is_hidden(id, pane));
        tab.is_some_and(|tab| self.close_app_view(id, tab, None))
    }

    /// Has a client show this in a tab, read now when it is another PR or
    /// ticket than it had there, or close what it shows.
    fn tell_view(&mut self, id: ClientId, tab: TabId, view: Option<OpenView>) {
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let Some(n) = c.native.as_mut() else {
            return;
        };
        let shown = view.as_ref().map(|v| v.shown.clone());
        let target = shown.as_ref().map(Viewed::target);
        let last = match view {
            Some(view) => n.views.insert(tab, view),
            None => n.views.remove(&tab),
        };
        let said = ToNative::View { tab, shown };
        let _ = c.tx.send(ServerMsg::Native(said));
        c.dirty = true;
        // What the lookups know now is what it was told of, so its copy, up
        // to a minute old, is to have that.
        let is_another = target != last.map(|v| v.shown.target());
        if let Some(target) = target.filter(|_| is_another) {
            self.frontend_reads_soon(target);
        }
    }

    /// What a client said of the view it has open in a tab.
    pub(super) fn native_view_said(&mut self, id: ClientId, tab: TabId, said: ViewSaid) {
        if let ViewSaid::Pictures { diagrams, links } = said {
            return self.view_draws(id, tab, diagrams, links);
        }
        if said == ViewSaid::Clicked {
            // In use, and the window's own, as with a pane clicked.
            let over = self.clients.get(&id).and_then(|c| c.view_in(tab));
            if let Some(over) = over.map(|v| v.over) {
                self.native_pane(id, over);
            }
        }
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        let Some(n) = c.native.as_mut() else {
            return;
        };
        let Some(view) = n.views.get_mut(&tab) else {
            return;
        };
        match said {
            ViewSaid::Closed => {
                n.views.remove(&tab);
            }
            ViewSaid::Clicked => view.keys = view.beside,
            ViewSaid::Offers(offers) => view.offers = offers,
            ViewSaid::Pictures { .. } => {}
        }
        c.dirty = true;
    }

    /// Gets a view the pictures it asked for, off this task, while Settings'
    /// "Pictures and diagrams in the views" is on.
    fn view_draws(
        &mut self,
        client: ClientId,
        tab: TabId,
        mut diagrams: Vec<String>,
        mut links: Vec<String>,
    ) {
        let view = self.clients.get(&client).and_then(|c| c.view_in(tab));
        let Some(held) = view.map(|v| Arc::downgrade(&v.held.0)) else {
            return;
        };
        if !settings::is_on(settings::Key::VIEW_IMAGES) {
            return;
        }
        if let Some(Viewed::Ticket(id)) = view.map(|v| &v.shown)
            && !Ticket::parse(id).is_some_and(|t| t.fetches_pictures())
        {
            links.clear();
        }
        diagrams.truncate(AT_ONE_ASK);
        links.truncate(AT_ONE_ASK);
        let tx = self.tx.clone();
        let send = move |of: &str, image: Option<RgbaImage>| {
            let drawn = Drawn {
                client,
                tab,
                of: of.to_string(),
                image: image.map(|i| (crate::ui::images::picture_key(&i), Arc::new(i))),
            };
            let _ = tx.send(Event::to::<NativeClients>(NativeEvent::ViewPicture(drawn)));
        };
        if !links.is_empty() {
            let (send, held) = (send.clone(), held.clone());
            tokio::task::spawn_blocking(move || {
                pictures::fetch_each(&links, &held, |link, image| send(link, Some(image)));
            });
        }
        if !diagrams.is_empty() {
            tokio::task::spawn_blocking(move || {
                let is_open = || held.strong_count() > 0;
                let light = crate::status::theme::light();
                pictures::draw_diagrams(&diagrams, light, is_open, |source, drawn| {
                    let held = held.upgrade();
                    let image = drawn.ok().zip(held);
                    send(
                        source,
                        image.and_then(|(i, held)| pictures::reserve(&held, i).ok()),
                    );
                });
            });
        }
    }

    /// Sends a client's view a picture it asked for, if it is still open.
    pub(crate) fn native_view_drawn(&mut self, drawn: Drawn) {
        let Drawn {
            client,
            tab,
            of,
            image,
        } = drawn;
        let is_open = self
            .clients
            .get(&client)
            .is_some_and(|c| c.view_in(tab).is_some());
        if !is_open {
            return;
        }
        // None is larger than is sent (`pictures::LONGEST`).
        let picture = image.map(|(content, image)| InView {
            of: of.clone(),
            key: self.send_picture(client, content, &image, true),
            bytes: image.as_raw().len(),
        });
        if let Some(c) = self.clients.get_mut(&client)
            && let Some(n) = c.native.as_mut()
            && let Some(view) = n.views.get_mut(&tab)
        {
            let key = picture.as_ref().map(|p| p.key);
            view.put(&of, picture);
            let said = ToNative::ViewPicture { tab, of, key };
            let _ = c.tx.send(ServerMsg::Native(said));
        }
    }

    /// The pictures in a client's views, which it is to keep.
    pub(super) fn view_pictures(&self, id: ClientId) -> Vec<u64> {
        let native = self.clients.get(&id).and_then(|c| c.native.as_ref());
        let views = native.into_iter().flat_map(|n| n.views.values());
        views
            .flat_map(|v| v.pictures.iter().map(|p| p.key))
            .collect()
    }

    /// Whether a client has a view of this open, which reads it though no
    /// tab is on it any more.
    pub(in crate::mux) fn is_in_an_app_view(&self, id: &str) -> bool {
        let natives = self.clients.values().filter_map(|c| c.native.as_ref());
        natives
            .flat_map(|n| n.views.values())
            .any(|v| v.shown.id() == id)
    }

    /// A press on the pane beside a client's view gives the pane the keys.
    pub(super) fn native_pressed(&mut self, id: ClientId, at: (u16, u16)) {
        let area = self.clients.get(&id).and_then(|c| {
            let session = self.session(&c.session)?;
            Some(session.area_for(self.tabs.get(&session.current)?))
        });
        if area.is_some_and(|area| area.contains(at.into())) {
            self.native_view_left(id);
        }
    }

    fn native_view_left(&mut self, id: ClientId) {
        let tab = self.tab_before(id);
        if let Some(c) = self.clients.get_mut(&id)
            && let Some(n) = c.native.as_mut()
            && let Some(view) = tab.and_then(|t| n.views.get_mut(&t))
        {
            c.dirty |= std::mem::take(&mut view.keys);
        }
    }

    fn tab_before(&self, id: ClientId) -> Option<TabId> {
        let c = self.clients.get(&id)?;
        Some(self.session(&c.session)?.current)
    }

    /// The view a client has open in the tab in front of it.
    pub(crate) fn app_view(&self, id: ClientId) -> Option<&OpenView> {
        let tab = self.tab_before(id)?;
        self.clients.get(&id)?.view_in(tab)
    }

    /// Whether what is typed goes to a client's own view.
    pub(crate) fn app_view_has_keys(&self, id: ClientId) -> bool {
        let Some(view) = self.app_view(id) else {
            return false;
        };
        let is_elsewhere = self.mission_in_front(id)
            || self
                .clients
                .get(&id)
                .is_some_and(|c| self.sidebar_focused(&c.session));
        #[cfg(feature = "coordinator")]
        let is_elsewhere =
            is_elsewhere || self.part::<crate::coordinator::Coordinator>().focused(id);
        !is_elsewhere
            && if view.beside {
                view.keys
            } else {
                self.current_pane(id) == Some(view.over)
            }
    }

    /// What a client's view in front offers the palette, as the view's
    /// program answers on its socket, which this has none of.
    pub(super) fn app_view_answer(&self, id: ClientId) -> Option<Answered> {
        let view = self.app_view(id).filter(|_| self.app_view_has_keys(id))?;
        let commands = view.offers.iter().map(|name| Listed {
            name: name.clone(),
            key: String::new(),
            tag: String::new(),
        });
        let front = InFront {
            commands: commands.collect(),
            ..InFront::default()
        };
        Some((
            Front::View(view.shown.view()),
            front,
            std::path::PathBuf::new(),
        ))
    }

    /// Has a client's view in front do something of its own: read itself
    /// again, or open its page.
    pub(crate) fn app_view_runs(&mut self, id: ClientId, offer: &str) {
        let Some(tab) = self.tab_before(id) else {
            return;
        };
        if let Some(c) = self.clients.get(&id) {
            let offer = offer.to_string();
            let said = ToNative::ViewRun { tab, offer };
            let _ = c.tx.send(ServerMsg::Native(said));
        }
    }

    /// An action on the tab's current pane while a client's view is over it
    /// or beside it: done here when it is the view's.
    pub(in crate::mux) fn app_view_takes(&mut self, id: ClientId, action: &Action) -> bool {
        let Some((tab, beside)) = self.tab_before(id).zip(self.app_view(id).map(|v| v.beside))
        else {
            return false;
        };
        let has_keys = self.app_view_has_keys(id);
        match action {
            Action::ClosePane | Action::CloseHere if has_keys => self.tell_view(id, tab, None),
            // Which goes on to give the tab's Claude the keys, if it has one.
            Action::FocusClaude => {
                self.tell_view(id, tab, None);
                return self.tab_claude_pane(tab).is_none();
            }
            Action::SelectPane(Direction::Left) if beside && has_keys => self.native_view_left(id),
            Action::SelectPane(Direction::Right) if beside && !has_keys => {
                self.native_view_said(id, tab, ViewSaid::Clicked);
            }
            Action::NextPane | Action::LastPane if beside => {
                if has_keys {
                    self.native_view_left(id);
                } else {
                    self.native_view_said(id, tab, ViewSaid::Clicked);
                }
            }
            // Of the program under it.
            Action::CopyMode | Action::SendPrefix if has_keys => {}
            _ => return false,
        }
        true
    }

    /// Where a client's view in front goes, from the panes drawn for it;
    /// closes the views whose place has gone.
    pub(super) fn native_view(
        &mut self,
        id: ClientId,
        panes: &[(PaneId, Rect)],
    ) -> Option<ViewArea> {
        let open = self.clients.get(&id)?.native.as_ref()?.views.iter();
        let gone: Vec<TabId> = open
            .filter(|(tab, v)| {
                !self.tabs.get(*tab).is_some_and(|t| {
                    let is_lone = matches!(t.layout, Layout::Pane(_));
                    t.layout.contains(v.over) && (is_lone || !v.beside)
                })
            })
            .map(|(tab, _)| *tab)
            .collect();
        for tab in gone {
            self.tell_view(id, tab, None);
        }
        let tab = self.tab_before(id)?;
        let view = self.app_view(id)?;
        let spare = view.beside.then(|| self.spare_beside(tab)).flatten();
        // Over the pane once the window is too narrow for both, with the
        // keys, which the pane can't be seen to take.
        let over = panes.iter().find(|(p, _)| *p == view.over);
        if view.beside && spare.is_none() {
            let native = self.clients.get_mut(&id)?.native.as_mut()?;
            native.views.get_mut(&tab)?.keys = true;
        }
        let at = spare
            .map(|(_, spare)| spare)
            .or(over.map(|(_, area)| *area))?;
        let boxed = self
            .clients
            .get(&id)
            .is_some_and(|c| c.overlays.main().iter().any(|l| !l.overlay.lets_through()));
        Some(ViewArea {
            x: at.x,
            y: at.y,
            cols: at.width,
            rows: at.height,
            covered: false,
            focused: self.app_view_has_keys(id) && !boxed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(of: &str, key: u64, bytes: usize) -> InView {
        let of = of.into();
        InView { of, key, bytes }
    }

    #[test]
    fn another_pr_shown_lets_go_of_the_last_ones_pictures() {
        let pr = |pr: &str, own| Viewed::Pr {
            pr: pr.into(),
            several: true,
            own,
        };
        let view = OpenView {
            shown: pr("acme/web#1", true),
            over: PaneId(1),
            beside: false,
            keys: false,
            offers: Vec::new(),
            known: None,
            pictures: vec![picture("a", 7, 40)],
            held: Holds::default(),
        };
        let held = Arc::downgrade(&view.held.0);
        let mut view = view.showing(pr("acme/web#1", false), None);
        assert_eq!(view.pictures, [picture("a", 7, 40)]);
        // One drawn again takes the last one's place and its memory.
        let holds = |v: &OpenView| v.held.0.load(std::sync::atomic::Ordering::Relaxed);
        view.held.0.store(90, std::sync::atomic::Ordering::Relaxed);
        view.put("a", Some(picture("a", 8, 50)));
        assert_eq!((view.pictures.len(), holds(&view)), (1, 50));
        view.put("a", None);
        assert_eq!((view.pictures.len(), holds(&view)), (0, 0));
        assert!(held.upgrade().is_some());
        let view = view.showing(pr("acme/web#2", true), None);
        assert!(view.pictures.is_empty() && held.upgrade().is_none());
    }
}

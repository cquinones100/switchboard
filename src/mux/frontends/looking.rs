//! What a frontend has in front, and what is typed into it.
//!
//! A tab in front of a frontend whose window has the focus is being looked
//! at: seen a moment later, as a terminal's is (`Server::agent_seen`), its
//! notifications held back. The macOS app's keys come over the native
//! connection, which counts as using it (`frontends_app_used`). A pane on two
//! screens is one program with one size, so it takes the one of the screen
//! used last, and goes back to its tab's once a terminal showing it is used.
//! One a frontend no longer shows (its tab left, another pane zoomed) keeps
//! the size it had there until a terminal shows it, or the frontend goes, so
//! its program and its rows are left as they were for when it is back.

use switchboard_protocol::frontend::{Frontend, Looking};
use switchboard_protocol::input::{self as wire, Input};

use super::limits::{self, Audience};
use super::{Connection, ConnectionId, Frontends};
use crate::mux::input::{self, Key, KeyCode, Mods, Mouse, MouseButton, MouseKind};
use crate::mux::server::Server;
use crate::mux::{PaneId, TabId};

fn mods_of(held: wire::Held) -> Mods {
    Mods {
        shift: held.shift,
        alt: held.alt,
        ctrl: held.ctrl,
    }
}

fn code_of(code: wire::KeyCode) -> KeyCode {
    match code {
        wire::KeyCode::Char(c) => KeyCode::Char(c),
        wire::KeyCode::F(n) => KeyCode::F(n),
        wire::KeyCode::Enter => KeyCode::Enter,
        wire::KeyCode::Tab => KeyCode::Tab,
        wire::KeyCode::BackTab => KeyCode::BackTab,
        wire::KeyCode::Backspace => KeyCode::Backspace,
        wire::KeyCode::Esc => KeyCode::Esc,
        wire::KeyCode::Left => KeyCode::Left,
        wire::KeyCode::Right => KeyCode::Right,
        wire::KeyCode::Up => KeyCode::Up,
        wire::KeyCode::Down => KeyCode::Down,
        wire::KeyCode::Home => KeyCode::Home,
        wire::KeyCode::End => KeyCode::End,
        wire::KeyCode::PageUp => KeyCode::PageUp,
        wire::KeyCode::PageDown => KeyCode::PageDown,
        wire::KeyCode::Insert => KeyCode::Insert,
        wire::KeyCode::Delete => KeyCode::Delete,
    }
}

fn mouse_of(mouse: wire::Mouse) -> Mouse {
    Mouse {
        kind: match mouse.kind {
            wire::MouseKind::Press => MouseKind::Press,
            wire::MouseKind::Release => MouseKind::Release,
            wire::MouseKind::Drag => MouseKind::Drag,
            wire::MouseKind::Move => MouseKind::Move,
        },
        button: match mouse.button {
            wire::MouseButton::None => MouseButton::None,
            wire::MouseButton::Left => MouseButton::Left,
            wire::MouseButton::Middle => MouseButton::Middle,
            wire::MouseButton::Right => MouseButton::Right,
            wire::MouseButton::WheelUp => MouseButton::WheelUp,
            wire::MouseButton::WheelDown => MouseButton::WheelDown,
            wire::MouseButton::WheelLeft => MouseButton::WheelLeft,
            wire::MouseButton::WheelRight => MouseButton::WheelRight,
        },
        col: mouse.col,
        row: mouse.row,
        mods: mods_of(mouse.held),
    }
}

impl Server {
    /// Something was done in a frontend. In one on the computer, it is being
    /// there (src/presence.rs), and what it shows takes its size.
    pub(super) fn frontend_used(&mut self, id: ConnectionId) {
        let now = std::time::Instant::now();
        let connections = &mut self.part_mut::<Frontends>().connections;
        let Some(c) = connections.get_mut(&id) else {
            return;
        };
        c.used = Some(now);
        let looking = c.looking.clone();
        let is_here = c.on_the_computer();
        if is_here {
            let watch = self.part_mut::<crate::presence::Watch>();
            (watch.last_input, watch.typed) = (now, true);
        }
        self.frontend_sizes_again(looking.as_ref());
    }

    pub(super) fn frontend_looking(&mut self, id: ConnectionId, mut looking: Looking) {
        let connections = &self.part::<Frontends>().connections;
        let Some(audience) = connections.get(&id).map(|c| c.audience()) else {
            return;
        };
        let is_seen = |pane: PaneId| self.seen_pane(audience, pane).is_ok();
        looking.panes.retain(|s| is_seen(PaneId(s.pane.0)));
        let front = looking.tab.as_ref().map(|t| TabId(t.0));
        let is_focused = looking.focused;
        let connections = &mut self.part_mut::<Frontends>().connections;
        let was = connections
            .get_mut(&id)
            .and_then(|c| c.looking.replace(looking.clone()));
        // The app also says what nobody there did, as a pane that closed.
        let has_come = was.as_ref().is_none_or(|w| !w.focused);
        if is_focused && (has_come || !self.frontend_is_the_app(id)) {
            self.frontend_used(id);
        }
        // Seen once it has been there a moment, as a terminal's is.
        let was_in_front = was.as_ref().filter(|w| w.focused).map(|w| w.tab.clone());
        if let Some(tab) = front.filter(|tab| is_focused && self.sees_tab(audience, *tab))
            && was_in_front != Some(looking.tab.clone())
        {
            self.agent_focus(tab);
        }
        self.frontend_sizes_again(was.as_ref());
        self.frontend_sizes_again(Some(&looking));
        let has_moved = was.map(|w| w.tab) != Some(looking.tab);
        if has_moved {
            self.rest_browser_views();
        }
        // A page waits for the tab to be looked at.
        if let Some(tab) = front.filter(|_| has_moved || (is_focused && has_come)) {
            self.beside_shown(tab);
        }
    }

    /// The app's window was used: what it shows takes its size.
    pub(in crate::mux) fn frontends_app_used(&mut self) {
        let now = std::time::Instant::now();
        let connections = &mut self.part_mut::<Frontends>().connections;
        let mut apps = Vec::new();
        for c in connections.values_mut() {
            if c.frontend == Frontend::Mac {
                c.used = Some(now);
                apps.extend(c.looking.clone());
            }
        }
        for looking in apps {
            self.frontend_sizes_again(Some(&looking));
        }
    }

    /// The tabs in front in the app's windows.
    pub(in crate::mux) fn app_fronts(&self) -> Vec<TabId> {
        let connections = self.part::<Frontends>().connections.values();
        let apps = connections.filter(|c| c.frontend == Frontend::Mac);
        let tabs = apps.filter_map(|c| c.looking.as_ref()?.tab.as_ref());
        tabs.map(|tab| TabId(tab.0)).collect()
    }

    /// Whether a pane is on the screen of an app's window.
    pub(crate) fn app_shows(&self, pane: PaneId) -> bool {
        let mut connections = self.part::<Frontends>().connections.values();
        connections.any(|c| c.frontend == Frontend::Mac && c.shows(pane).is_some())
    }

    /// Whether a frontend on the computer, not a phone, is connected.
    pub(in crate::mux) fn frontend_is_here(&self) -> bool {
        let mut connections = self.part::<Frontends>().connections.values();
        connections.any(|c| c.on_the_computer())
    }

    /// Whether a tab is in front of a frontend whose window has the focus.
    pub(crate) fn frontend_looks_at(&self, tab: TabId) -> bool {
        self.frontends_at(tab).next().is_some()
    }

    /// Whether one of those was used since `at`, in seconds since the epoch.
    pub(crate) fn frontend_used_at(&self, tab: TabId, at: i64) -> bool {
        let now = crate::util::now_secs();
        let mut used = self.frontends_at(tab).filter_map(|c| c.used);
        used.any(|used| now - (used.elapsed().as_secs() as i64) > at)
    }

    fn frontends_at(&self, tab: TabId) -> impl Iterator<Item = &Connection> {
        let connections = self.part::<Frontends>().connections.values();
        connections.filter(move |c| {
            let has_it = |l: &Looking| l.focused && l.tab.as_ref().is_some_and(|t| t.0 == tab.0);
            c.looking.as_ref().is_some_and(has_it) && self.sees_tab(c.audience(), tab)
        })
    }

    /// Whether a tab is there for an audience now: for the phone, one
    /// running Claude while the phone app is on.
    fn sees_tab(&self, audience: Audience, tab: TabId) -> bool {
        audience == Audience::Full
            || (limits::turned_off(audience).is_ok() && self.claude_of(tab).is_ok())
    }

    /// The panes on a terminal's screen, with the session it shows.
    fn terminals_showing(&self, pane: PaneId) -> impl Iterator<Item = &crate::mux::server::Client> {
        let tab = self.panes.get(&pane).map(|slot| slot.tab);
        let shown = tab.filter(|tab| {
            let tab = self.tabs.get(tab);
            tab.is_some_and(|t| {
                let (active, _, zoomed) = self.shared_pane(t);
                t.layout.contains(pane) && (!zoomed || active == pane)
            })
        });
        let terminals = self.clients.values().filter(|c| c.native.is_none());
        terminals.filter(move |c| shown.is_some() && self.front_tab(c) == shown)
    }

    pub(super) fn frontend_is_the_app(&self, id: ConnectionId) -> bool {
        let connection = self.part::<Frontends>().connections.get(&id);
        connection.is_some_and(|c| c.frontend == Frontend::Mac)
    }

    /// Whether a pane is on the screen of a frontend other than `asking`,
    /// which doesn't show it itself.
    pub(super) fn shown_elsewhere(&self, asking: ConnectionId, pane: PaneId) -> bool {
        let connections = &self.part::<Frontends>().connections;
        let is_on = |id: &ConnectionId| {
            let c = &connections[id];
            c.shows(pane).is_some() && limits::turned_off(c.audience()).is_ok()
        };
        if connections.contains_key(&asking) && is_on(&asking) {
            return false;
        }
        connections.keys().any(|id| *id != asking && is_on(id))
            || self.terminals_showing(pane).next().is_some()
    }

    /// The size a frontend gives a pane, when it was used after every
    /// terminal showing the pane, remembered so it goes back to its tab's; the
    /// one it last had there while nothing shows it.
    pub(in crate::mux) fn frontend_size(&mut self, pane: PaneId) -> Option<(u16, u16)> {
        let connections = self.part::<Frontends>().connections.values();
        // The phone's screen of a pane is drawn at the pane's own size.
        let here = connections.filter(|c| c.on_the_computer());
        let shown = here.filter_map(|c| Some((c.used, c.shows(pane)?)));
        let Some((used, size)) = shown.max_by_key(|(used, _)| *used) else {
            let kept = self.part::<Frontends>().sized.get(&pane).copied();
            let is_off = self.terminals_showing(pane).next().is_none();
            return kept.filter(|_| is_off && self.frontend_is_here());
        };
        let is_last = self
            .terminals_showing(pane)
            .all(|c| used.is_some_and(|used| c.activity < used));
        if !is_last {
            return None;
        }
        self.part_mut::<Frontends>().sized.insert(pane, size);
        Some(size)
    }

    /// Sizes the panes a frontend shows, or showed, by who was used last.
    pub(super) fn frontend_sizes_again(&mut self, looking: Option<&Looking>) {
        let panes = looking.into_iter().flat_map(|l| &l.panes);
        self.frontends_size(panes.map(|s| PaneId(s.pane.0)).collect());
    }

    /// A terminal was used: the panes it shows at a frontend's size go back
    /// to its own.
    pub(in crate::mux) fn frontends_terminal_used(&mut self) {
        self.frontends_sizes_kept();
    }

    /// Sizes every pane at a frontend's size again.
    pub(super) fn frontends_sizes_kept(&mut self) {
        let sized = &self.part::<Frontends>().sized;
        if !sized.is_empty() {
            self.frontends_size(sized.keys().copied().collect());
        }
    }

    fn frontends_size(&mut self, panes: Vec<PaneId>) {
        for pane in panes {
            let size = self.frontend_size(pane);
            let tab = self.panes.get(&pane).map(|slot| slot.tab);
            let sized = &mut self.part_mut::<Frontends>().sized;
            match size {
                Some((cols, rows)) => {
                    let slot = self.panes.get_mut(&pane);
                    let Some(slot) = slot.filter(|s| s.pane.size() != (cols, rows)) else {
                        continue;
                    };
                    slot.pane.resize(cols, rows);
                }
                None if sized.remove(&pane).is_some() => {
                    if let Some(tab) = tab {
                        self.relayout(tab);
                    }
                }
                None => continue,
            }
            if let Some(tab) = tab {
                self.dirty_tab(tab);
            }
        }
    }

    /// Input for a pane's program, sent as the pane's modes ask, as a
    /// terminal's keys and pastes are. The phone has none.
    pub(super) fn frontend_input(
        &mut self,
        id: ConnectionId,
        audience: Audience,
        pane: PaneId,
        given: Input,
    ) {
        if audience == Audience::Phone || !self.panes.contains_key(&pane) {
            return;
        }
        self.frontend_used(id);
        let is_typed = !matches!(given, Input::Mouse(_));
        if is_typed {
            self.leave_copy(pane);
        }
        let Some(slot) = self.panes.get_mut(&pane) else {
            return;
        };
        if is_typed && slot.pane.scrolled() > 0 {
            slot.pane.scroll_to_bottom();
        }
        match given {
            Input::Key { code, held } => {
                let key = Key::new(code_of(code), mods_of(held));
                self.type_into(pane, &|modes| input::encode_key(&key, modes));
            }
            Input::Paste { text } => {
                self.type_into(pane, &|modes| input::encode_paste(&text, modes));
            }
            Input::Mouse(mouse) => {
                if let Some(bytes) = input::encode_mouse(&mouse_of(mouse), &slot.pane.modes()) {
                    let _ = slot.pane.write(&bytes);
                }
            }
        }
    }

    // ── A pane's page ───────────────────────────────────────────────────────

    /// A frontend's own web view of a pane's page went somewhere: the pane's
    /// page from then on. One the server told it to go to is the pane's
    /// already, and is counted here, as it says it opened it.
    #[cfg(feature = "browser")]
    pub(super) fn frontend_page(&mut self, id: ConnectionId, pane: Option<PaneId>, address: &str) {
        let Ok(address) = crate::browser::check_address(address) else {
            return;
        };
        let was_told = pane.and_then(|p| self.page_in(p)).as_ref() == Some(&address);
        let f = self.part_mut::<Frontends>();
        let Some(c) = f.connections.get_mut(&id) else {
            return;
        };
        if c.audience() != Audience::Full {
            return;
        }
        // One beside a view's item is no tab's: it is only counted.
        let Some(pane) = pane else {
            tokio::task::spawn_blocking(move || crate::browser::cdp::count(&address));
            return;
        };
        let is_new = c.pages.insert(pane, address.clone()).as_ref() != Some(&address);
        if was_told && is_new {
            tokio::task::spawn_blocking(move || crate::browser::cdp::count(&address));
        } else {
            self.page_moved(pane, &address, true);
        }
    }

    /// Has the apps showing a pane's page read it again where it is, which
    /// is counted as each says it opened it.
    pub(crate) fn page_again(&mut self, pane: PaneId) {
        #[cfg(feature = "browser")]
        for c in self.part_mut::<Frontends>().connections.values_mut() {
            c.pages.remove(&pane);
        }
        for c in self.clients.values() {
            crate::mux::native::tell_page_again(c, pane);
        }
    }

    #[cfg(not(feature = "browser"))]
    pub(super) fn frontend_page(&mut self, _: ConnectionId, _: Option<PaneId>, _address: &str) {}

    /// A pane's page sent to an address, or to a search for the words typed.
    #[cfg(feature = "browser")]
    pub(super) fn frontend_goes(&mut self, pane: PaneId, typed: &str) -> Result<(), String> {
        use crate::browser::address;
        let to = address::go(typed, &address::search_page())?;
        // There already, it is read again.
        if self.page_in(pane).as_deref() == Some(to.url()) {
            self.page_again(pane);
        }
        self.page_moved(pane, to.url(), false);
        Ok(())
    }

    #[cfg(not(feature = "browser"))]
    pub(super) fn frontend_goes(&mut self, _pane: PaneId, _typed: &str) -> Result<(), String> {
        Err("This build has no browser view.".into())
    }
}

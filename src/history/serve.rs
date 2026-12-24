//! A tab's history on the server, as the `Histories` part: what the hooks and
//! the panes' output keep (`Histories::hook`, `Histories::touched`), the
//! snapshots taken on its tick, M-h opening the view (`open_history`), the
//! view kept current as it is drawn (`before_draw`), the transcript of the
//! session it shows read off the server's task (`HistoryEvent`), and each
//! pane's sessions handed over through a restart in place.

use crate::settings::Key;
use std::path::PathBuf;

use serde_json::Value;

use super::lanes::Lanes;
use super::timeline::Model;
use super::view::HistoryView;
use super::{Histories, Reading};
use crate::agent::Hook;
use crate::agent::transcript::Cursor;
use crate::mux::keys::Action;
use crate::mux::part::{Ctx, Part};
use crate::mux::server::ClientId;
use crate::mux::server::Event;
use crate::mux::{PaneId, TabId};
use crate::{paths, settings, util};

/// What a read of a transcript off the server's task found.
#[derive(Debug)]
pub enum HistoryEvent {
    Read {
        pane: PaneId,
        session: String,
        /// What the transcript says, taken in as far as it has grown, with
        /// where the next read starts and the context window; `None` when
        /// it couldn't be read.
        read: Option<(super::lanes::Lanes, u64, u64)>,
    },
}

fn on() -> bool {
    settings::is_on(Key::TAB_HISTORY)
}

impl Part for Histories {
    fn name(&self) -> &'static str {
        "tab history"
    }

    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        self.tick(ctx);
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<HistoryEvent>() {
            self.event(ctx, *event);
        }
    }

    fn pane_closed(&mut self, pane: PaneId) {
        self.forget(pane);
    }

    fn hand_over(&self, handover: &mut crate::mux::upgrade::Handover) {
        handover.history = self.handed();
    }

    fn take_up(&mut self, ctx: &mut dyn Ctx, handover: &crate::mux::upgrade::Handover) {
        if !on() {
            return;
        }
        let now = util::now_secs();
        for (pane, handed) in &handover.history {
            if ctx.pane(*pane).is_some() {
                Histories::take_up(self, *pane, handed, now);
            }
        }
    }
}

impl Histories {
    /// A hook from a pane's Claude: its session, and its state once the
    /// hook has been applied.
    pub fn hook(&mut self, ctx: &mut dyn Ctx, pane: PaneId, hook: &Hook, payload: &Value) {
        if !on() {
            return;
        }
        let now = util::now_secs();
        let session = payload
            .get("session_id")
            .and_then(Value::as_str)
            .unwrap_or("");
        let transcript = payload
            .get("transcript_path")
            .and_then(Value::as_str)
            .filter(|t| !t.is_empty())
            .map(PathBuf::from);
        let start = (hook.event == "SessionStart").then_some(hook.source.as_str());
        let cwd = payload.get("cwd").and_then(Value::as_str).unwrap_or("");
        self.session(pane, session, transcript, start, cwd, now);
        let state = ctx.agents().state(pane);
        self.state(pane, state, now);
        // A commit shows on the screen as its call ends, which is no change
        // of state: the next tick takes it, so moving to the commit shows it.
        let command = payload
            .pointer("/tool_input/command")
            .and_then(Value::as_str)
            .unwrap_or("");
        if matches!(hook.event.as_str(), "PostToolUse" | "PostToolUseFailure")
            && super::lanes::is_commit(command)
        {
            self.marked(pane);
        }
    }

    /// A pane drew something.
    /// On the tick: a snapshot of each Claude pane that changed and is due
    /// one, and the transcripts of the histories open read on.
    fn tick(&mut self, ctx: &mut dyn Ctx) {
        if !on() {
            if !self.records.is_empty() {
                self.clear();
            }
            return;
        }
        let now = util::now_secs();
        // A state changed without a hook (a permission prompt denied or
        // escaped, a finished tab seen, a pane gone back to its shell) is
        // taken in here, at the time the agent says it began, or now.
        // A pane gone however it went (its tab closed whole, say) takes its
        // history with it.
        let alive = &ctx.panes();
        self.records.retain(|p, _| alive.contains_key(p));
        self.earlier.retain(|p, _| alive.contains_key(p));
        let panes: Vec<PaneId> = self.records.keys().copied().collect();
        for pane in panes {
            let agent = ctx.agents().get(pane);
            let state = agent.and_then(|a| a.state);
            let since = agent.map(|a| a.since).filter(|s| *s > 0 && state.is_some());
            self.state(pane, state, since.unwrap_or(now).min(now));
        }
        for pane in self.due(now) {
            match ctx.pane(pane) {
                Some(slot) => {
                    let lines = slot.pane.styled_lines();
                    self.shoot(pane, now, lines);
                }
                None => self.forget(pane),
            }
        }
        for (pane, session) in Self::open_panes(ctx) {
            self.read(ctx, pane, session);
        }
    }

    /// The panes a client shows the history of, with the earlier session
    /// it shows, if one.
    fn open_panes(ctx: &dyn Ctx) -> Vec<(PaneId, Option<usize>)> {
        let mut panes: Vec<(PaneId, Option<usize>)> = ctx
            .clients()
            .values()
            .filter_map(|c| {
                c.overlays
                    .find::<HistoryView>()
                    .map(|v| (v.pane, v.session))
            })
            .collect();
        panes.sort();
        panes.dedup();
        panes
    }

    /// A pane's session `which` (an earlier one's place, `None` being
    /// the one it has): its ID, transcript and what has been read of it.
    fn reading_mut(
        &mut self,
        pane: PaneId,
        which: Option<usize>,
    ) -> Option<(String, Option<PathBuf>, &mut Reading)> {
        match which {
            None => self
                .records
                .get_mut(&pane)
                .map(|r| (r.session.clone(), r.transcript.clone(), &mut r.read)),
            Some(i) => self
                .earlier
                .get_mut(&pane)
                .and_then(|e| e.get_mut(i))
                .map(|e| (e.session.clone(), e.transcript.clone(), &mut e.read)),
        }
    }

    /// Reads on in a pane's transcript (of the earlier session `which`,
    /// else its own), off the server's task, unless a read is under way.
    fn read(&mut self, ctx: &mut dyn Ctx, pane: PaneId, which: Option<usize>) {
        let Some((session, Some(file), read)) = self.reading_mut(pane, which) else {
            return;
        };
        if read.reading || (which.is_some() && read.tried) {
            return;
        }
        read.reading = true;
        let offset = read.offset;
        let mut lanes = read.lanes.clone();
        let tx = ctx.queue();
        let state = paths::state_dir();
        // Read and parsed here, off the server's task: a transcript read
        // from its start can be tens of megabytes.
        tokio::task::spawn_blocking(move || {
            let mut cursor = Cursor { offset };
            let mut read_on = |lanes: &mut Lanes| cursor.read(&file, u64::MAX, |l| lanes.take(l));
            let read = match read_on(&mut lanes) {
                Ok(true) => {
                    lanes = Lanes::default();
                    read_on(&mut lanes)
                }
                other => other,
            };
            let read = read.ok().map(|_| {
                let (used, _) = crate::usage::sessions::context_of(&state, &session);
                let window = lanes.window(used);
                (lanes, cursor.offset, window)
            });
            let _ = tx.send(Event::to::<Histories>(HistoryEvent::Read {
                pane,
                session,
                read,
            }));
        });
    }

    fn event(&mut self, ctx: &mut dyn Ctx, event: HistoryEvent) {
        match event {
            HistoryEvent::Read {
                pane,
                session,
                read,
            } => {
                let at = self
                    .records
                    .get_mut(&pane)
                    .filter(|r| r.session == session)
                    .map(|r| &mut r.read)
                    .or_else(|| {
                        self.earlier
                            .get_mut(&pane)?
                            .iter_mut()
                            .find(|e| e.session == session)
                            .map(|e| &mut e.read)
                    });
                let Some(record) = at else {
                    return;
                };
                record.reading = false;
                record.tried = true;
                if let Some((lanes, next, window)) = read {
                    record.lanes = lanes;
                    record.offset = next;
                    record.window = window;
                }
                self.dirty(ctx, pane);
            }
        }
    }

    /// Draws again the clients showing a pane's history.
    fn dirty(&mut self, ctx: &mut dyn Ctx, pane: PaneId) {
        for c in ctx.clients_mut().values_mut() {
            if c.overlays
                .find::<HistoryView>()
                .is_some_and(|v| v.pane == pane)
            {
                c.dirty = true;
            }
        }
    }

    /// M-h: the history of the tab in front, its Claude's.
    pub fn open_history(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        if !on() {
            ctx.say(
                Some(client),
                "A tab's history is off: turn on \"Tab history\" in Settings",
            );
            return;
        }
        let Some(tab) = ctx
            .clients()
            .get(&client)
            .and_then(|c| ctx.session(&c.session))
            .map(|s| s.current)
        else {
            return;
        };
        let Some(pane) = self.pane(ctx, tab).or_else(|| self.seed(ctx, tab)) else {
            ctx.say(
                Some(client),
                "This tab has no Claude session, so it has no history yet",
            );
            return;
        };
        let toggles = ctx
            .bindings()
            .root
            .iter()
            .filter(|(_, a)| **a == Action::History)
            .map(|(k, _)| *k)
            .collect();
        // A Claude parked behind a tool in its place (the diff, a PR or
        // ticket view) comes back beside it first, as M-p's "side" brings
        // it, so typing that closes the history reaches it.
        let parked = ctx
            .tab(tab)
            .is_some_and(|t| !t.layout.panes().contains(&pane));
        if parked {
            ctx.unpark_beside(pane);
        }
        // The pane it shows has the focus (the sidebar's given up too), so
        // typing that closes it goes to the Claude whose screen was up.
        let in_layout = ctx
            .tab(tab)
            .is_some_and(|t| t.layout.panes().contains(&pane));
        if !in_layout {
            // Still behind its tool: typing would reach another pane.
            ctx.say(
                Some(client),
                "This tab's Claude is behind a tool that couldn't make room for it, so its history isn't shown",
            );
            return;
        }
        ctx.uncover(client, pane);
        ctx.focus_pane(pane);
        // Out of copy mode too, which would take the typing.
        ctx.leave_copy(pane);
        ctx.open(client, Box::new(HistoryView::new(tab, pane, toggles)), None);
        self.read(ctx, pane, None);
    }

    /// Search everything's tab found in its conversation: the tab, with its
    /// history open at `at`, the moment it was said; the tab alone when it
    /// has no history.
    pub fn at(&mut self, ctx: &mut dyn Ctx, client: ClientId, tab: TabId, at: i64) {
        ctx.mission_go(client, tab);
        self.open_history(ctx, client);
        let Some(c) = ctx.client_mut(client) else {
            return;
        };
        if let Some(view) = c.overlays.find_mut::<HistoryView>()
            && view.tab == tab
        {
            // Kept as asked: a history seeded just now reads its transcript
            // after this, and only then knows where it starts.
            view.shown = Some(at);
            c.dirty = true;
        }
    }

    /// The tab's Claude pane, of those with a history.
    fn pane(&self, ctx: &dyn Ctx, tab: TabId) -> Option<PaneId> {
        let panes = ctx.tab_panes(tab);
        let active = ctx.tab(tab).map(|t| t.active);
        panes
            .iter()
            .copied()
            .filter(|p| self.get(*p).is_some())
            .max_by_key(|p| Some(*p) == active)
    }

    /// A history for the tab's Claude pane from the session the sidebar's
    /// read knows for it, when its Claude has run no hook since the server
    /// started (one restarted on a new build): its lanes come from the
    /// transcript, its screen is kept from now on.
    fn seed(&mut self, ctx: &mut dyn Ctx, tab: TabId) -> Option<PaneId> {
        let active = ctx.tab(tab).map(|t| t.active);
        let (pane, session, transcript) = ctx
            .tab_panes(tab)
            .into_iter()
            .filter_map(|p| {
                let read = ctx.sidebar_row(p)?;
                let session = read.session.as_ref()?.session_id.clone();
                Some((p, session, read.transcript.clone()))
            })
            .max_by_key(|(p, _, _)| Some(*p) == active)?;
        let now = util::now_secs();
        self.session(pane, &session, transcript, None, "", now);
        let agent = ctx.agents().get(pane);
        let state = agent.and_then(|a| a.state);
        let since = agent.map(|a| a.since).filter(|s| *s > 0 && state.is_some());
        self.state(pane, state, since.unwrap_or(now).min(now));
        self.marked(pane);
        self.get(pane).map(|_| pane)
    }

    /// Keeps a client's history view on its tab's place, with its model and
    /// the screen at the moment shown; closes it once its tab isn't in
    /// front or its pane has gone.
    pub fn before_draw(&mut self, ctx: &mut dyn Ctx, id: ClientId) {
        let Some(c) = ctx.clients().get(&id) else {
            return;
        };
        let Some(view) = c.overlays.find::<HistoryView>() else {
            return;
        };
        let (tab, pane, shown, which) = (view.tab, view.pane, view.shown, view.session);
        let session = ctx.session(&c.session);
        let place = session
            .filter(|s| s.current == tab)
            .and_then(|s| ctx.tab(tab).map(|t| s.area_for(t)))
            // In a box of its own in the app, not over its panes.
            .map(|area| match c.native {
                Some(_) => ratatui::layout::Rect::new(0, 0, c.cols, c.rows),
                None => area,
            });
        let (Some(area), Some(record), Some(slot)) = (place, self.get(pane), ctx.pane(pane)) else {
            ctx.close_overlays(id, "history");
            return;
        };
        let now = util::now_secs();
        let earlier = self.earlier(pane);
        // An earlier session shows from its transcript alone: its span is
        // its first entry to its last, with no state seen and no screen.
        let (model, screen, label, unread, unreadable) = match which
            .and_then(|i| earlier.get(i).map(|e| (i, e)))
        {
            Some((i, e)) => {
                let lanes = &e.read.lanes;
                let start = lanes.first.unwrap_or(now);
                let model = Model {
                    start,
                    now: lanes.last.unwrap_or(start).max(start) + 1,
                    states: Vec::new(),
                    lanes: lanes.clone(),
                    window: e.read.window,
                };
                let label = format!(
                    "session {} of {} · before {}",
                    i + 1,
                    earlier.len() + 1,
                    e.before
                );
                let unread = !e.read.tried && !e.read.reading;
                let unreadable = e.transcript.is_none() || (e.read.tried && lanes.first.is_none());
                (model, None, Some(label), unread, unreadable)
            }
            None => {
                let model = Model {
                    start: record.start(),
                    now,
                    states: record.states.clone(),
                    lanes: record.read.lanes.clone(),
                    window: record.read.window,
                };
                let screen = match shown {
                    None => Some(slot.pane.styled_lines()),
                    Some(at) => record.shot_settled(at).map(|s| s.lines.clone()),
                };
                let label = (!earlier.is_empty())
                    .then(|| format!("session {} of {}", earlier.len() + 1, earlier.len() + 1));
                let unreadable = record.transcript.is_none()
                    || (record.read.tried && record.read.lanes.first.is_none());
                (model, screen, label, false, unreadable)
            }
        };
        let sessions = earlier.len() + 1;
        let header = !ctx
            .tab(tab)
            .is_some_and(|t| t.zoomed || session.is_some_and(|s| s.headerless(t)));
        let caps = crate::mux::graphics::round_ends(&c.term);
        let c = ctx.client_mut(id).expect("checked above");
        if let Some(view) = c.overlays.find_mut::<HistoryView>() {
            view.area = Some(area);
            view.model = model;
            view.screen = screen;
            view.unreadable = unreadable;
            view.sessions = sessions;
            view.label = label;
            view.settle();
            view.header = header;
            view.caps = caps;
        }
        // An earlier session switched to is read at once, not on the next
        // tick.
        if unread {
            self.read(ctx, pane, which);
        }
    }

    /// What the header says of the moment a client's history shows on
    /// `tab`, and whether it is open there.
    pub fn shown(&self, ctx: &dyn Ctx, client: ClientId, tab: TabId) -> (bool, Option<String>) {
        let view = ctx
            .clients()
            .get(&client)
            .and_then(|c| c.overlays.find::<HistoryView>())
            .filter(|v| v.tab == tab);
        match view {
            None => (false, None),
            Some(v) => (true, v.viewing(util::now_secs())),
        }
    }
}

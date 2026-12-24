//! The coordinator on the server (src/coordinator/mod.rs): starting its
//! pane as Settings' `coordinator` says and keeping it running, the events
//! that wake it, its hooks, M-C showing it beside the tab in front and the
//! keys it takes then, and its line in `list`.

use std::time::Instant;

use ratatui::layout::Rect;
use serde_json::{Value, json};

use super::{APP_HEADER, Coordinator, LEAST_COLUMNS, Shown, TAB, Wake};
use crate::agent::screen;
use crate::agent::{Hook, State};
use crate::facts::{Facts, PrState};
use crate::mux::compose::{self, Frame};
use crate::mux::input::{Key, KeyCode, Mouse, MouseButton, MouseKind};
use crate::mux::pane::PaneView;
use crate::mux::part::{Ctx, Part};
use crate::mux::server::{ClientId, Reply};
use crate::mux::upgrade::Handover;
use crate::mux::{PaneId, TabId};
use crate::{settings, util};

/// The size its pane starts at, before a client shows it.
const START_SIZE: (u16, u16) = (100, 40);

/// Whether the coordinator is on in Settings.
fn on() -> bool {
    settings::is_on(super::SETTING)
}

/// Its note's title, from Settings' `coordinator_note`.
fn note_title() -> String {
    settings::setting(super::NOTE)
        .and_then(|v| v.as_str().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Coordination".into())
}

fn note_path() -> std::path::PathBuf {
    super::note_file(&crate::notes::store::notes_dir(), &note_title())
}

fn note_modified() -> Option<std::time::SystemTime> {
    std::fs::metadata(note_path())
        .and_then(|m| m.modified())
        .ok()
}

/// Every client drawn again: the sidebar's row and the pane shown.
fn redraw(ctx: &mut dyn Ctx) {
    ctx.redraw_everywhere();
}

impl Part for Coordinator {
    fn name(&self) -> &'static str {
        "coordinator"
    }

    /// Its share of the tick: started while it is on and not running (no
    /// sooner than `RESTART_AFTER` after it last started), ended while it is
    /// off, its note looked at, and what waits typed once it sleeps.
    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        if !on() {
            self.stop(ctx);
            return;
        }
        if let Some(pane) = self.pane
            && ctx.pane(pane).is_none()
        {
            self.ended(ctx);
        }
        // Another note chosen: started again on it, resumed, once it
        // sleeps, so its permissions name the new one; a session given
        // another skill, fresh.
        if self.pane.is_some()
            && (self.note != note_title() || self.stale_skill)
            && !matches!(
                self.pane.and_then(|p| ctx.agents().state(p)),
                Some(State::Working | State::Waiting)
            )
        {
            self.restart(ctx);
        }
        let due = self
            .started
            .is_none_or(|at| at.elapsed() >= super::RESTART_AFTER);
        if self.pane.is_none() && due {
            self.start(ctx);
        }
        // A client gone shows it no more.
        let clients = ctx.clients();
        self.shown.retain(|c, _| clients.contains_key(c));
        self.note_look();
        self.flush(ctx);
    }

    /// Its pane, which no tab holds, and what waits.
    fn hand_over(&self, handover: &mut Handover) {
        handover.coordinator = self.pane;
        handover.coordinator_state = self.handed();
    }

    /// Its pane, handed over by the build before an upgrade, running on
    /// when the upgrade put it back; down (between restarts) or lost, what
    /// waits still goes to the one started next.
    fn take_up(&mut self, ctx: &mut dyn Ctx, handover: &Handover) {
        let pane = handover.coordinator.filter(|p| ctx.pane(*p).is_some());
        self.adopted(pane, handover.coordinator_state.clone());
    }
}

impl Coordinator {
    /// Whether `pane` is the coordinator's.
    pub fn is(&self, pane: PaneId) -> bool {
        self.pane == Some(pane)
    }

    /// Starts its pane: Claude on Settings' model, resuming the session
    /// kept, or fresh with its skill.
    fn start(&mut self, ctx: &mut dyn Ctx) {
        if self.started.is_none() {
            self.load();
        }
        let dir = super::dir();
        let notes = crate::notes::store::notes_dir();
        self.note = note_title();
        let note = super::note_file(&notes, &self.note);
        let written = std::fs::create_dir_all(super::posts_dir()).and_then(|()| {
            let mut permissions = super::permissions(&note, &super::posts_dir());
            // Switchboard's statusline too, as every Claude it starts in a
            // pane gets it (`plugin::pane_settings`), since its `--settings`
            // file is the one Claude Code takes.
            let ours = crate::setup::claude_settings::ours()["statusLine"].clone();
            if ours.is_object() && crate::setup::plugin::statusline_wanted() {
                permissions["statusLine"] = ours;
            }
            let text = serde_json::to_string_pretty(&permissions).unwrap_or_default();
            util::write_atomic(super::settings_file(), text.as_bytes())
        });
        if let Err(e) = written {
            eprintln!("coordinator: couldn't write its settings: {e}");
        }
        let model = settings::setting(super::MODEL)
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default();
        // A session given another skill isn't resumed, since it would
        // follow the skill it started with.
        let skill = super::skill_hash();
        let resume = self
            .saved
            .session
            .clone()
            .filter(|_| self.saved.skill.as_deref() == Some(skill.as_str()));
        if resume.is_none() {
            self.saved.session = None;
            self.saved.skill = Some(skill);
            self.save();
        }
        self.stale_skill = false;
        let command = super::command(
            &crate::worktree::work_shell(),
            &super::model_of(&model, "sonnet"),
            &super::settings_file(),
            resume.as_deref(),
        );
        self.started = Some(Instant::now());
        self.resumed = resume.is_some();
        self.ready = false;
        let (cols, rows) = START_SIZE;
        match ctx.spawn_pane(TAB, Some(dir), Some(command), cols, rows) {
            Ok(pane) => {
                // A fresh session is given its skill, a model call.
                if resume.is_none() {
                    crate::requests::count("Anthropic", "claude", "coordinator: started");
                }
                self.pane = Some(pane);
                self.note_seen = note_modified();
            }
            Err(e) => eprintln!("coordinator: couldn't start: {e:#}"),
        }
        redraw(ctx);
    }

    /// Its pane, handed over by the build before an upgrade, running on:
    /// its session started long since, and its session's ID kept.
    fn adopted(&mut self, pane: Option<PaneId>, handed: super::Handed) {
        *self = Coordinator {
            pane,
            started: pane.map(|_| Instant::now()),
            ready: pane.is_some() && handed.ready,
            note: note_title(),
            pending: handed.pending,
            ..Coordinator::default()
        };
        self.load();
        self.stale_skill =
            pane.is_some() && self.saved.skill.as_deref() != Some(super::skill_hash().as_str());
        self.note_seen = note_modified();
    }

    /// Its pane ended: a resumed session that ended at once couldn't be
    /// resumed, so the next start is fresh.
    fn ended(&mut self, ctx: &mut dyn Ctx) {
        self.pane = None;
        self.ready = false;
        let at_once = self
            .started
            .is_some_and(|at| at.elapsed() < super::FAILED_WITHIN);
        if self.resumed && at_once {
            self.saved.session = None;
            self.save();
        }
        self.shown.clear();
        redraw(ctx);
    }

    /// Ends its pane and starts it again at once, resumed, keeping what
    /// waits.
    fn restart(&mut self, ctx: &mut dyn Ctx) {
        if let Some(pane) = self.pane.take()
            && let Some(mut slot) = ctx.take_pane(pane)
        {
            slot.pane.kill();
            ctx.agents_mut().retain(|p| p != pane);
        }
        self.ready = false;
        self.start(ctx);
    }

    /// Ends it, with Settings' `coordinator` off; its session stays kept,
    /// to resume when it is turned on again.
    fn stop(&mut self, ctx: &mut dyn Ctx) {
        let Some(pane) = self.pane.take() else {
            return;
        };
        if let Some(mut slot) = ctx.take_pane(pane) {
            slot.pane.kill();
        }
        ctx.agents_mut().retain(|p| p != pane);
        let saved = std::mem::take(&mut self.saved);
        *self = Coordinator {
            saved,
            ..Coordinator::default()
        };
        redraw(ctx);
    }

    fn save(&self) {
        let mut saved = self.saved.clone();
        saved.pending = self.pending.clone();
        let text = serde_json::to_string(&saved).unwrap_or_default();
        let written = std::fs::create_dir_all(super::dir())
            .and_then(|()| util::write_atomic(super::state_file(), text.as_bytes()));
        if let Err(e) = written {
            eprintln!("coordinator: couldn't keep its session: {e}");
        }
    }

    /// Its note changed since last seen, not by its own edits (which its
    /// hooks mark seen): it is woken.
    fn note_look(&mut self) {
        if self.editing_note {
            return;
        }
        let now = note_modified();
        if now == self.note_seen {
            return;
        }
        // A note made or removed wakes nothing: it made it, or there is
        // nothing to read.
        let changed = self.note_seen.is_some() && now.is_some();
        self.note_seen = now;
        if changed {
            self.push(&Wake::NoteChanged { note: note_title() });
        }
    }

    /// Something that wakes it: kept until it sleeps, then typed.
    pub fn wake(&mut self, ctx: &mut dyn Ctx, wake: Wake) {
        if !on() {
            return;
        }
        self.load_once();
        self.push(&wake);
        self.save();
        self.flush(ctx);
    }

    /// Not started yet: what is kept is read first, so saving keeps its
    /// session.
    fn load_once(&mut self) {
        if self.started.is_none() {
            self.load();
            self.started = Instant::now().checked_sub(super::RESTART_AFTER);
        }
    }

    /// Types what waits, once it may (`Coordinator::take_due`).
    fn flush(&mut self, ctx: &mut dyn Ctx) {
        let Some(pane) = self.pane else {
            return;
        };
        // A message you left half written in its prompt waits too, rather
        // than going in with the events after it.
        let drafted = ctx.pane(pane).is_some_and(|slot| {
            crate::agent::screen::draft_in(&slot.pane.text(0), &slot.pane.typed_text(0))
                .is_some_and(|d| !d.trim().is_empty())
        });
        let asleep = !drafted
            && !matches!(
                ctx.agents().state(pane),
                Some(State::Working | State::Waiting)
            );
        if let Some(text) = self.take_due(asleep, Instant::now()) {
            ctx.type_into_claude(pane, screen::message_presses(&text));
            crate::requests::count("Anthropic", "claude", "coordinator: woken");
            self.save();
        }
    }

    /// A tab's Claude got to a state: finished or waiting on you wakes it,
    /// but for a tab of autopilot's, which it leaves alone.
    pub fn tab_state(&mut self, ctx: &mut dyn Ctx, tab: TabId, state: Option<State>) {
        let autopilot_tab = ctx
            .tab(tab)
            .is_some_and(|t| t.opts.contains_key(crate::autopilot::OPENED));
        if !on() || autopilot_tab {
            return;
        }
        let (number, name) = (ctx.tab_number(tab), ctx.tab_label_without_pr_title(tab));
        match state {
            Some(State::Done) => self.wake(ctx, Wake::Finished { tab: number, name }),
            Some(State::Waiting) => self.wake(ctx, Wake::Waiting { tab: number, name }),
            _ => {}
        }
    }

    /// The tabs' facts before `new` takes their place: a PR that was open
    /// and now has merged wakes it, an autopilot tab's too, so its note
    /// ticks the item autopilot landed.
    pub fn facts(&mut self, ctx: &mut dyn Ctx, new: &Facts) {
        if !on() {
            return;
        }
        let mut merged = Vec::new();
        for (tab, facts) in new {
            let Some(pr) = &facts.pr else {
                continue;
            };
            // A merge it was never told of, kept by the PR's address in
            // state.json, so one that merged while the server restarted is
            // news, and one told before (a tab kept open, or reopened) never
            // is again.
            self.load_once();
            let told = self.saved.told.contains(&pr.url);
            if !told && pr.state == PrState::Merged {
                merged.push(Wake::Merged {
                    tab: ctx.tab_number(*tab),
                    name: ctx.tab_label_without_pr_title(*tab),
                    number: pr.number,
                    url: pr.url.clone(),
                });
            }
        }
        if merged.is_empty() {
            return;
        }
        for wake in &merged {
            if let Wake::Merged { url, .. } = wake {
                self.saved.tell(url);
            }
        }
        self.save();
        for wake in merged {
            self.wake(ctx, wake);
        }
    }

    /// An autopilot tab just landed: its PR's merge wakes it, when the tab
    /// has one it wasn't told of that merged, as GitHub last answered or as
    /// its landing marked it (`@autopilot_merged`, which comes before the
    /// next lookup), since autopilot may close the tab before GitHub is next
    /// asked; with no PR, the landing itself, once it pushed or merged; with
    /// a PR not merged (open or closed), or none and nothing pushed (back in
    /// the main clone having landed nothing), nothing, a merge told when
    /// GitHub answers it.
    pub fn landed(&mut self, ctx: &mut dyn Ctx, tab: TabId) {
        if !on() {
            return;
        }
        self.load_once();
        let (number, name) = (ctx.tab_number(tab), ctx.tab_label_without_pr_title(tab));
        let pr = ctx.facts().get(&tab).and_then(|f| f.pr.clone());
        let marked_merged = ctx.tab(tab).is_some_and(crate::autopilot::marked_merged);
        let landed_something = ctx.tab(tab).is_some_and(crate::autopilot::landed_something);
        match pr {
            Some(pr) if self.saved.told.contains(&pr.url) => {}
            // Not merged, open or closed: nothing is done yet, whatever
            // was pushed.
            Some(pr) if !(pr.state == PrState::Merged || marked_merged) => {}
            Some(pr) => {
                self.saved.tell(&pr.url);
                self.save();
                self.wake(
                    ctx,
                    Wake::Merged {
                        tab: number,
                        name,
                        number: pr.number,
                        url: pr.url,
                    },
                );
            }
            None if landed_something => {
                self.wake(ctx, Wake::Landed { tab: number, name });
            }
            None => {}
        }
    }

    /// A hook from its session: its state, its session's ID kept for a
    /// restart, its note marked seen after its own edits, and what waits
    /// typed once it sleeps. Answers nothing, as every hook.
    pub fn hook(&mut self, ctx: &mut dyn Ctx, pane: PaneId, event: &str, payload: &Value) -> Reply {
        let hook = Hook::read(event, payload);
        let now = util::now_secs();
        // A prompt that reached you (in auto mode, only its Notification
        // says so) is a wait, as for a tab's Claude.
        let changed = if hook.event == "Notification" {
            crate::agent::QUESTION_KINDS.contains(&hook.kind.as_str()) && {
                let shown = ctx.agents().turn_over(pane) && ctx.prompt_shown(pane);
                ctx.agents_mut().wait(pane, now, false, shown)
            }
        } else {
            ctx.agents_mut().apply(pane, &hook, now, false)
        };
        if hook.agent.is_empty() {
            ctx.agents_mut().heard(pane, &hook, util::now_ms());
        }
        if let Some(session) = payload.get("session_id").and_then(Value::as_str)
            && hook.agent.is_empty()
            && self.saved.session.as_deref() != Some(session)
        {
            self.saved.session = Some(session.to_string());
            self.save();
        }
        // Its own edit of its note, from the call's start to its end, is
        // no change from outside: the tick looks past it meanwhile, and
        // takes the note as seen once it is done. Any other call leaves
        // the note's look as it was, so your edit meanwhile still wakes it.
        let edits_note = matches!(hook.tool.as_str(), "Edit" | "Write" | "MultiEdit")
            && payload
                .pointer("/tool_input/file_path")
                .and_then(Value::as_str)
                .is_some_and(|f| std::path::Path::new(f) == note_path());
        match hook.event.as_str() {
            "SessionStart" => self.ready = true,
            "PreToolUse" if edits_note => self.editing_note = true,
            "PostToolUse" | "PostToolUseFailure" if edits_note => {
                self.editing_note = false;
                self.note_seen = note_modified();
            }
            "Stop" | "SessionEnd" => self.editing_note = false,
            _ => {}
        }
        if changed {
            redraw(ctx);
        }
        self.flush(ctx);
        Reply::ok("")
    }

    /// Its row in the sidebar's footer while it runs: its mark, and
    /// whether it works, waits on you or sleeps.
    pub fn row(&self, ctx: &dyn Ctx) -> Option<(crate::ui::kit::Mark, &'static str)> {
        use crate::ui::kit::Mark;
        Some(match ctx.agents().state(self.pane?) {
            Some(State::Working) => (Mark::Working, "working"),
            Some(State::Waiting) => (Mark::Needs, "waits on you"),
            _ => (Mark::Idle, "asleep"),
        })
    }

    /// Its pane printed something: the clients showing it are drawn again.
    pub fn output(&self, ctx: &mut dyn Ctx) {
        for id in self.shown.keys() {
            if let Some(c) = ctx.client_mut(*id) {
                c.dirty = true;
            }
        }
    }

    // ── M-C ─────────────────────────────────────────────────────────────────

    /// M-C: shows it beside the tab in front with the keys, or hides it.
    pub fn toggle(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        if !on() {
            ctx.say(
                Some(client),
                "The coordinator is off in Settings (Coordinator).",
            );
            return;
        }
        if self.shown.remove(&client).is_some() {
            redraw(ctx);
            return;
        }
        if self.pane.is_none() {
            self.start(ctx);
        }
        if self.pane.is_none() {
            ctx.say(Some(client), "The coordinator couldn't start.");
            return;
        }
        if let Some(session) = ctx.clients().get(&client).map(|c| c.session.clone())
            && ctx.sidebar_focused(&session)
        {
            ctx.sidebar_leave(&session);
        }
        self.shown.insert(
            client,
            Shown {
                focused: true,
                at: None,
            },
        );
        redraw(ctx);
    }

    /// Whether a client shows it with the keys.
    pub(crate) fn focused(&self, client: ClientId) -> bool {
        self.shown.get(&client).is_some_and(|s| s.focused)
    }

    /// Where it goes for a client: the side panel's spare columns beside
    /// the tab in front when they are wide enough, else the tab's right half.
    fn place(ctx: &dyn Ctx, client: ClientId) -> Option<Rect> {
        let c = ctx.clients().get(&client)?;
        let s = ctx.session(&c.session)?;
        let tab = ctx.tab(s.current)?;
        // The app puts it beside its panes, under the tab's header.
        if c.native.is_some() {
            let cols = (c.cols / 5 * 2).max(LEAST_COLUMNS).min(c.cols);
            return Some(Rect::new(0, 0, cols, c.rows.saturating_sub(APP_HEADER)));
        }
        let (spread, area) = (s.spread_for(tab), s.area_for(tab));
        let spare = crate::mux::beside::spare_of(spread, area).filter(|r| r.width >= LEAST_COLUMNS);
        Some(spare.unwrap_or_else(|| {
            let half = area.width / 2;
            Rect::new(area.x + half, area.y, area.width - half, area.height)
        }))
    }

    /// Before a client is drawn: its pane sized to the box it goes in.
    pub fn before_draw(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        if !self.shown.contains_key(&client) {
            return;
        }
        let inner = Self::place(ctx, client).map(|r| {
            Rect::new(
                r.x + 1,
                r.y + 1,
                r.width.saturating_sub(2),
                r.height.saturating_sub(2),
            )
        });
        if let Some(shown) = self.shown.get_mut(&client) {
            shown.at = inner;
        }
        if let (Some(inner), Some(slot)) = (inner, self.pane.and_then(|p| ctx.pane_mut(p)))
            && inner.width > 0
            && inner.height > 0
        {
            slot.pane.resize(inner.width, inner.height);
        }
    }

    /// Draws it for a client that shows it, over the tab, greying the
    /// tab's panes while it has the keys.
    pub fn draw(&self, ctx: &dyn Ctx, frame: &mut Frame, client: ClientId) {
        let Some(shown) = self.shown.get(&client) else {
            return;
        };
        let (Some(outer), Some(slot)) = (
            Self::place(ctx, client),
            self.pane.and_then(|p| ctx.pane(p)),
        ) else {
            return;
        };
        let palette = crate::status::theme::palette();
        if shown.focused
            && let Some(area) = ctx
                .clients()
                .get(&client)
                .filter(|c| c.native.is_none())
                .and_then(|c| ctx.session(&c.session))
                .and_then(|s| Some(s.area_for(ctx.tab(s.current)?)))
        {
            compose::tint_inactive(&mut frame.buf, area, palette.inactive_bg);
        }
        let outer = outer.intersection(frame.area());
        frame.links.clear_area(outer);
        let title = match self.pane.and_then(|p| ctx.agents().state(p)) {
            Some(State::Working) => "Coordinator · working",
            Some(State::Waiting) => "Coordinator · waits on you",
            _ => "Coordinator · asleep",
        };
        let inner = compose::draw_box(&mut frame.buf, outer, title);
        if inner.width == 0 || inner.height == 0 {
            return;
        }
        let at = slot.pane.render(
            &mut frame.buf,
            inner,
            &PaneView {
                focused: shown.focused,
                dim: false,
                live: false,
            },
        );
        slot.pane.put_links(inner, frame.area(), &mut frame.links);
        if shown.focused {
            frame.cursor = at;
            frame.cursor_style = Some(slot.pane.cursor_style());
        } else {
            compose::tint_inactive(&mut frame.buf, inner, palette.inactive_bg);
        }
    }

    /// A workspace key pressed while it has the keys: the keys go back to
    /// the tab, where the key acts (M-c, a move between panes, a tab),
    /// unless it is M-C itself.
    pub fn action(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        action: &crate::mux::keys::Action,
    ) {
        if *action != crate::mux::keys::Action::Coordinator {
            self.unfocus(ctx, client);
        }
    }

    /// Gives it the keys back, where it still shows.
    pub(crate) fn focus(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        if let Some(shown) = self.shown.get_mut(&client) {
            shown.focused = true;
            redraw(ctx);
        }
    }

    /// Takes the keys from it, as a picture chosen beside the pane does.
    pub(crate) fn unfocus(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        if let Some(shown) = self.shown.get_mut(&client)
            && shown.focused
        {
            shown.focused = false;
            redraw(ctx);
        }
    }

    /// A key while it has the keys: Escape gives them back to the tab,
    /// anything else is its. False when it hasn't the keys.
    pub fn key(&mut self, ctx: &mut dyn Ctx, client: ClientId, key: Key, raw: &[u8]) -> bool {
        if !self.focused(client) {
            return false;
        }
        // The sidebar taken into (M-s) has the keys from then on.
        if let Some(session) = ctx.clients().get(&client).map(|c| c.session.clone())
            && ctx.sidebar_focused(&session)
        {
            if let Some(shown) = self.shown.get_mut(&client) {
                shown.focused = false;
            }
            redraw(ctx);
            return false;
        }
        if key.code == KeyCode::Esc && key.mods.is_empty() {
            if let Some(shown) = self.shown.get_mut(&client) {
                shown.focused = false;
            }
            redraw(ctx);
            return true;
        }
        let Some(slot) = self.pane.and_then(|p| ctx.pane_mut(p)) else {
            return false;
        };
        if slot.pane.scrolled() > 0 {
            slot.pane.scroll_to_bottom();
        }
        let bytes = crate::mux::input::encode_key(&key, &slot.pane.modes());
        let bytes = if bytes.is_empty() {
            raw.to_vec()
        } else {
            bytes
        };
        let _ = slot.pane.write(&bytes);
        self.typed = Some(Instant::now());
        true
    }

    /// Text pasted while it has the keys goes to it.
    pub fn paste(&mut self, ctx: &mut dyn Ctx, client: ClientId, text: &str) -> bool {
        if !self.focused(client) {
            return false;
        }
        let Some(slot) = self.pane.and_then(|p| ctx.pane_mut(p)) else {
            return false;
        };
        let bytes = crate::mux::input::encode_paste(text, &slot.pane.modes());
        let _ = slot.pane.write(&bytes);
        self.typed = Some(Instant::now());
        true
    }

    /// The mouse over it: a press takes the keys there, the wheel scrolls
    /// its history; a press elsewhere gives them back to the tab and goes
    /// on to what is there. True when it was its.
    pub fn mouse(&mut self, ctx: &mut dyn Ctx, client: ClientId, m: Mouse) -> bool {
        let Some(shown) = self.shown.get(&client).copied() else {
            return false;
        };
        let inside = shown.at.is_some_and(|r| {
            let outer = Rect::new(
                r.x.saturating_sub(1),
                r.y.saturating_sub(1),
                r.width + 2,
                r.height + 2,
            );
            outer.contains(ratatui::layout::Position::new(m.col, m.row))
        });
        if !inside {
            if m.kind == MouseKind::Press && shown.focused {
                if let Some(s) = self.shown.get_mut(&client) {
                    s.focused = false;
                }
                redraw(ctx);
            }
            return false;
        }
        match (m.kind, m.button) {
            (MouseKind::Press, MouseButton::WheelUp | MouseButton::WheelDown) => {
                let lines = if m.button == MouseButton::WheelUp {
                    3
                } else {
                    -3
                };
                if let Some(slot) = self.pane.and_then(|p| ctx.pane_mut(p)) {
                    slot.pane.scroll(lines);
                }
            }
            (MouseKind::Press, _) => {
                if let Some(s) = self.shown.get_mut(&client) {
                    s.focused = true;
                }
            }
            // A move or a release over it changes nothing.
            _ => return true,
        }
        redraw(ctx);
        true
    }

    /// Its line in `list`: its pane as a tab's are listed, with the Claude
    /// session in front for its address; nothing while it isn't running.
    pub fn json(&self, ctx: &dyn Ctx) -> Value {
        let Some(pane) = self.pane else {
            return Value::Null;
        };
        let Some(slot) = ctx.pane(pane) else {
            return Value::Null;
        };
        json!({
            "id": pane.to_string(),
            "cwd": ctx.pane_own_dir(pane).map(|d| d.to_string_lossy().into_owned()),
            "command": slot.pane.foreground_command(),
            "agent": ctx.agent_json(pane),
            "claude": ctx.sidebar_row(pane).and_then(|r| {
                let s = r.session.as_ref()?;
                Some(json!({
                    "session": s.session_id,
                    "peer": {
                        "session": s.peer_session,
                        "pid": s.pid,
                        "name": s.peer_name,
                        "socket": s.socket,
                    },
                }))
            }),
        })
    }
}

//! The parts on the server: the registry's tick, events, handover and
//! commands run, and `Server` as the one `Ctx`, each of its methods
//! answered from the server's own state or the part that keeps it.

use super::super::{Direction, PaneId, TabId};
use super::*;
use crate::agent::State;
use crate::mux::server::{Client, ClientId, Event, Opened, PaneSlot, Server, Session, Tab};
use crate::mux::upgrade::Handover;
use crate::settings::Key;
use crate::tabs::prs::TabPr;
use crate::ui::Overlay;
use std::any::{Any, TypeId};
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::time::Duration;
use tokio::sync::mpsc;

impl Server {
    /// Each part's share of the tick, in the registry's order.
    pub(crate) fn parts_tick(&mut self) {
        for id in self.parts.ids() {
            if let Some(mut part) = self.parts.take(id) {
                part.on_tick(self);
                self.parts.put(part);
                (self as &mut dyn Ctx).run_pending(id);
            }
        }
    }

    /// Each part's share of the handover.
    pub(crate) fn parts_hand_over(&self, handover: &mut Handover) {
        for id in self.parts.ids() {
            if let Some(part) = self.parts.get_dyn(id) {
                part.hand_over(handover);
            }
        }
    }

    /// A pane closed: each part lets go of what it kept of it.
    pub(crate) fn parts_pane_closed(&mut self, pane: PaneId) {
        for id in self.parts.ids() {
            match self.parts.get_dyn_mut(id) {
                Some(part) => part.pane_closed(pane),
                None => self.parts.pending.push((
                    id,
                    Box::new(move |ctx: &mut dyn Ctx| {
                        if let Some(part) = ctx.parts_mut().get_dyn_mut(id) {
                            part.pane_closed(pane);
                        }
                    }),
                )),
            }
        }
    }

    /// Just before the exec of the build the server restarts on.
    pub(crate) fn parts_before_exec(&mut self) {
        for id in self.parts.ids() {
            if let Some(part) = self.parts.get_dyn_mut(id) {
                part.before_exec();
            }
        }
    }

    /// Each part's share of the handover taken up.
    pub(crate) fn parts_take_up(&mut self, handover: &Handover) {
        for id in self.parts.ids() {
            if let Some(mut part) = self.parts.take(id) {
                part.take_up(self, handover);
                self.parts.put(part);
            }
        }
    }

    /// A part's command, run in it.
    pub(crate) fn run_part_command(
        &mut self,
        id: TypeId,
        client: ClientId,
        name: &str,
        pane: Option<PaneId>,
    ) {
        if let Some(mut part) = self.parts.take(id) {
            part.run(self, client, name, pane);
            self.parts.put(part);
            (self as &mut dyn Ctx).run_pending(id);
        }
    }

    /// Each part but `except` told that something changed (`Part::changed`).
    pub(crate) fn parts_changed(&mut self, except: Option<TypeId>) {
        for id in self.parts.ids() {
            if Some(id) == except {
                continue;
            }
            if let Some(mut part) = self.parts.take(id) {
                part.changed(self);
                self.parts.put(part);
                (self as &mut dyn Ctx).run_pending(id);
            }
        }
    }

    /// A part's event, handed to it.
    pub(crate) fn part_event(&mut self, id: TypeId, event: Box<dyn Any + Send>) {
        if let Some(mut part) = self.parts.take(id) {
            part.on_event(self, event);
            self.parts.put(part);
            (self as &mut dyn Ctx).run_pending(id);
        }
    }

    /// Runs a part's method with the server at hand.
    pub fn with<P: Part, R>(&mut self, f: impl FnOnce(&mut P, &mut dyn Ctx) -> R) -> R {
        (self as &mut dyn Ctx).with(f)
    }

    /// `notify`, from the server's own code.
    pub fn notify<P: Part>(&mut self, f: impl FnOnce(&mut P, &mut dyn Ctx) + Send + 'static) {
        (self as &mut dyn Ctx).notify(f)
    }

    pub fn part<P: Part>(&self) -> &P {
        self.parts.get::<P>()
    }

    pub fn part_mut<P: Part>(&mut self) -> &mut P {
        self.parts.get_mut::<P>()
    }
}

impl Ctx for Server {
    fn parts(&self) -> &Parts {
        &self.parts
    }

    fn parts_mut(&mut self) -> &mut Parts {
        &mut self.parts
    }

    fn queue(&self) -> mpsc::UnboundedSender<Event> {
        self.tx.clone()
    }

    fn send_later(&self, after: Duration, event: Event) {
        Server::send_later(self, after, event);
    }

    fn redraw_everywhere(&mut self) {
        Server::redraw_everywhere(self);
    }

    fn agents(&self) -> &crate::agent::Agents {
        &self.agents
    }

    fn agents_mut(&mut self) -> &mut crate::agent::Agents {
        &mut self.agents
    }

    fn landing(&self) -> &crate::sources::landing::Read {
        &self.sources.landing
    }

    fn notice_history_read(
        &mut self,
        read: std::collections::BTreeMap<String, Vec<crate::sidebar::history::Entry>>,
    ) {
        Server::notice_history_read(self, read);
    }

    fn notice_history_written(&mut self) {
        self.notice_history_writing = false;
    }

    fn notice_answered(&mut self, source: &str) {
        self.notice_history.answered.insert(source.to_string());
    }

    fn pane(&self, id: PaneId) -> Option<&PaneSlot> {
        self.panes.get(&id)
    }

    fn pane_mut(&mut self, id: PaneId) -> Option<&mut PaneSlot> {
        self.panes.get_mut(&id)
    }

    fn take_pane(&mut self, id: PaneId) -> Option<PaneSlot> {
        self.panes.remove(&id)
    }

    fn spawn_pane(
        &mut self,
        tab: TabId,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        cols: u16,
        rows: u16,
    ) -> anyhow::Result<PaneId> {
        Server::spawn_pane(self, tab, cwd, command, cols, rows)
    }

    fn pane_own_dir(&self, id: PaneId) -> Option<PathBuf> {
        Server::pane_own_dir(self, id)
    }

    fn clients(&self) -> &BTreeMap<ClientId, Client> {
        &self.clients
    }

    fn clients_mut(&mut self) -> &mut BTreeMap<ClientId, Client> {
        &mut self.clients
    }

    fn bindings(&self) -> &crate::mux::keys::Bindings {
        &self.bindings
    }

    fn set_bindings(&mut self, bindings: crate::mux::keys::Bindings) {
        self.bindings = bindings;
    }

    fn client_mut(&mut self, id: ClientId) -> Option<&mut Client> {
        self.clients.get_mut(&id)
    }

    fn session(&self, name: &str) -> Option<&Session> {
        Server::session(self, name)
    }

    fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.get(&id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.get_mut(&id)
    }

    fn tab_number(&self, tab: TabId) -> usize {
        Server::tab_number(self, tab)
    }

    fn tab_label_without_pr_title(&self, tab: TabId) -> String {
        Server::tab_label_without_pr_title(self, tab)
    }

    fn facts(&self) -> &crate::facts::Facts {
        &self.facts
    }

    fn say(&mut self, client: Option<ClientId>, text: &str) {
        Server::say(self, client, text);
    }

    fn prompt_shown(&self, pane: PaneId) -> bool {
        Server::prompt_shown(self, pane)
    }

    fn type_into_claude(&mut self, pane: PaneId, presses: Vec<crate::agent::screen::Press>) {
        Server::type_into_claude(self, pane, presses);
    }

    fn agent_json(&self, pane: PaneId) -> serde_json::Value {
        Server::agent_json(self, pane)
    }

    fn sidebar_focused(&self, session: &str) -> bool {
        self.sidebar.focused(session)
    }

    fn sidebar_leave(&mut self, session: &str) {
        Server::sidebar_leave(self, session);
    }

    fn sidebar_row(&self, pane: PaneId) -> Option<&crate::sidebar::PaneRead> {
        self.sidebar.panes.get(&pane)
    }

    fn sidebar_all_tabs(&self) -> Vec<crate::sidebar::TabModel> {
        Server::sidebar_all_tabs(self)
    }

    fn panes(&self) -> &HashMap<PaneId, PaneSlot> {
        &self.panes
    }

    fn plan_looked_for(&mut self, tab: TabId, looking: bool) {
        if looking {
            self.plans_looked_for.insert(tab);
        } else {
            self.plans_looked_for.remove(&tab);
        }
    }

    fn sources(&self) -> &crate::sources::Sources {
        &self.sources
    }

    fn save_stopped(&self, now: std::time::Instant) -> Option<std::time::Duration> {
        crate::mux::persist::stopped(self, now)
    }

    fn autopilot_mode(&self) -> crate::autopilot::Mode {
        match self.parts.try_get::<crate::autopilot::Autopilot>() {
            Some(autopilot) => autopilot.mode.clone(),
            None => crate::autopilot::Mode::read(&crate::paths::state_dir()),
        }
    }

    fn autopilot(&self) -> &crate::autopilot::Autopilot {
        self.part::<crate::autopilot::Autopilot>()
    }

    fn tab_names(&self) -> &crate::tabs::TabNames {
        &self.tab_names
    }

    fn notices(&self) -> &BTreeMap<String, Vec<crate::items::Item>> {
        &self.notices
    }

    fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    fn tabs(&self) -> &HashMap<TabId, Tab> {
        &self.tabs
    }

    fn mission_worktrees_removed(&mut self) {
        self.mission.revived.retain(|r| r.tree.is_dir());
        self.mission_worktrees(true);
        self.mission_revived(true);
    }

    fn latest_client(&self) -> Option<ClientId> {
        Server::latest_client(self)
    }

    fn pick_dir_boxed(&mut self, client: ClientId, title: &str, then: Then1<PathBuf>) {
        self.with(|w: &mut crate::work::serve::StartWork, ctx| {
            w.pick_dir_for(ctx, client, title, then)
        });
    }

    fn about_next(&mut self, client: ClientId, tab: TabId) {
        Server::about_next(self, client, tab);
    }

    fn open(&mut self, client: ClientId, overlay: Box<dyn Overlay>, then: Option<Then>) {
        let then = then.map(|f| -> crate::ui::Then {
            Box::new(move |server: &mut Server, client, outcome| f(server, client, outcome))
        });
        Server::open(self, client, overlay, then);
    }

    fn replace_program(
        &mut self,
        pane: PaneId,
        command: Option<Vec<String>>,
    ) -> anyhow::Result<()> {
        Server::replace_program(self, pane, command)
    }

    fn pane_dir(&self, pane: PaneId) -> Option<PathBuf> {
        Server::pane_dir(self, pane)
    }

    fn tab_claude_pane(&self, tab: TabId) -> Option<PaneId> {
        Server::tab_claude_pane(self, tab)
    }

    fn tab_path(&self, tab: TabId) -> Option<&std::path::Path> {
        Server::tab_path(self, tab)
    }

    fn tab_branch(&self, tab: TabId) -> Option<String> {
        self.tab_names
            .shown
            .get(&tab)
            .and_then(|s| s.branch.clone())
    }

    fn tab_current_pr(&self, tab: TabId) -> Option<crate::tabs::prs::TabPr> {
        Server::tab_current_pr(self, tab)
    }

    fn tab_current_pr_elsewhere(&self, tab: TabId) -> Option<crate::tabs::prs::TabPr> {
        Server::tab_current_pr_elsewhere(self, tab)
    }

    fn tab_pr_facts(&self, pr: &crate::tabs::prs::TabPr) -> Option<&crate::facts::PrFacts> {
        Server::tab_pr_facts(self, pr)
    }

    fn pr_body_held(&self, url: &str) -> Option<String> {
        Server::pr_body_held(self, url)
    }

    fn tab_ticket_at(&self, tab: TabId, dir: &std::path::Path) -> Option<crate::tickets::Ticket> {
        self.part::<crate::views::Views>()
            .tab_ticket_at(self, tab, dir)
    }

    fn ticket_known_short(&self, tab: TabId) -> Option<String> {
        crate::views::Views::ticket_known_short(self, tab)
    }

    fn ticket_held(&self, id: &str) -> Option<&serde_json::Value> {
        Server::ticket_held(self, id)
    }

    fn note_for(&self, tab: TabId) -> Option<String> {
        self.part::<crate::notes::serve::Notes>()
            .note_for(self, tab)
    }

    fn remote_claude_pane(&self, pane: PaneId) -> Result<(), String> {
        self.part::<crate::remote::serve::Remote>()
            .claude_pane(self, pane)
    }

    fn remote_prompt_of(&self, pane: PaneId) -> Option<crate::agent::screen::Prompt> {
        self.part::<crate::remote::serve::Remote>()
            .prompt_of(self, pane)
    }

    fn remote_asking(&self, pane: PaneId) -> bool {
        self.part::<crate::remote::serve::Remote>()
            .asking(self, pane)
    }

    fn remote_stoppable(&self, pane: PaneId) -> Result<(), String> {
        self.part::<crate::remote::serve::Remote>()
            .stoppable(self, pane)
    }

    #[cfg(feature = "phone")]
    fn phone_views_now(&mut self) -> Option<serde_json::Value> {
        Server::phone_views_now(self)
    }

    #[cfg(feature = "phone")]
    fn phone_finished(&mut self, done: crate::phone::mission::Finished) {
        Server::phone_finished(self, done);
    }

    fn tip(&mut self, name: &str, client: Option<ClientId>) -> bool {
        Server::tip(self, name, client)
    }

    fn routines_running(&self) -> usize {
        #[cfg(feature = "routines")]
        return self
            .part::<crate::routines::Routines>()
            .live
            .values()
            .filter(|l| l.started > 0)
            .count();
        #[cfg(not(feature = "routines"))]
        0
    }

    fn autopilot_open_tabs(&self) -> usize {
        let autopilot = self.part::<crate::autopilot::Autopilot>();
        let mode = &autopilot.mode;
        if crate::settings::is_on(Key::AUTOPILOT) && mode.on && !mode.paused {
            autopilot.pilot.counts.1
        } else {
            0
        }
    }

    fn away(&self) -> bool {
        Server::away(self)
    }
    fn pane_dir_as_said(&self, pane: PaneId) -> Option<PathBuf> {
        Server::pane_dir_as_said(self, pane)
    }
    fn pane_own_dir_as_said(&self, pane: PaneId) -> Option<PathBuf> {
        Server::pane_own_dir_as_said(self, pane)
    }

    fn mission_changed(&mut self) {
        Server::mission_changed(self)
    }

    fn usage_slots_changed(&mut self) {
        self.with(|u: &mut crate::usage::Usage, ctx| u.slots_changed(ctx))
    }

    fn close_overlays(&mut self, client: ClientId, kind: &str) {
        Server::close_overlays(self, client, kind)
    }
    fn unpark_beside(&mut self, parked: PaneId) -> bool {
        Server::unpark_beside(self, parked)
    }
    fn focus_pane(&mut self, pane: PaneId) {
        Server::focus_pane(self, pane)
    }
    fn leave_copy(&mut self, pane: PaneId) {
        Server::leave_copy(self, pane)
    }
    fn mission_go(&mut self, client: ClientId, tab: TabId) {
        Server::mission_go(self, client, tab)
    }
    fn tab_panes(&self, tab: TabId) -> Vec<PaneId> {
        Server::tab_panes(self, tab)
    }

    fn new_tab(
        &mut self,
        session: &str,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        name: Option<String>,
        opened: Opened,
    ) -> anyhow::Result<(TabId, PaneId)> {
        Server::new_tab(self, session, cwd, command, name, opened)
    }

    fn calendar_needs_tab(&mut self) -> bool {
        self.part_mut::<crate::day::Day>().calendar_needs_tab()
    }
    fn current_pane(&self, id: ClientId) -> Option<PaneId> {
        Server::current_pane(self, id)
    }
    fn mission_note(&mut self, client: ClientId, note: String) {
        Server::mission_note(self, client, note)
    }
    fn runs_claude(&self, pane: PaneId) -> bool {
        Server::runs_claude(self, pane)
    }
    fn set_notices(&mut self, source: &str, items: Vec<crate::items::Item>) {
        Server::set_notices(self, source, items)
    }
    fn set_tab_opt(&mut self, tab: TabId, name: &str, value: Option<&str>) {
        Server::set_tab_opt(self, tab, name, value)
    }
    fn tab_own_name(&self, tab: TabId) -> Option<&str> {
        Server::tab_own_name(self, tab)
    }

    fn pane_colors(&self) -> crate::mux::terminal::Colors {
        Server::pane_colors(self)
    }
    fn pass_graphics(&mut self, tab: TabId, commands: Vec<Vec<u8>>) {
        Server::pass_graphics(self, tab, commands)
    }
    fn picture_cell(&self) -> (u16, u16) {
        Server::picture_cell(self)
    }

    fn dirty_tab(&mut self, tab: TabId) {
        Server::dirty_tab(self, tab)
    }
    fn is_notices_tab(&self, tab: TabId) -> bool {
        Server::is_notices_tab(self, tab)
    }
    fn name_tab(&mut self, tab_id: TabId) {
        Server::name_tab(self, tab_id)
    }
    fn panes_with_parked(&self, tab: TabId) -> Vec<PaneId> {
        Server::panes_with_parked(self, tab)
    }
    fn split(
        &mut self,
        target: PaneId,
        side: Direction,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        percent: Option<u16>,
        background: bool,
    ) -> anyhow::Result<PaneId> {
        Server::split(self, target, side, cwd, command, percent, background)
    }
    fn tab_agent(&self, tab: TabId) -> Option<State> {
        Server::tab_agent(self, tab)
    }
    fn tab_label(&self, tab: TabId) -> String {
        Server::tab_label(self, tab)
    }

    fn notice_history_mark(
        &mut self,
        source: &str,
        id: &str,
        how: crate::sidebar::history::Sidebar,
        late: bool,
    ) {
        Server::notice_history_mark(self, source, id, how, late)
    }
    fn notices_dismissed(&mut self, source: &str, id: Option<&str>) {
        Server::notices_dismissed(self, source, id)
    }
    fn open_note(&mut self, client: ClientId, rel: &str) {
        self.with(|p: &mut crate::notes::serve::Notes, ctx| p.open_note(ctx, client, rel))
    }

    fn clear_beside(&mut self, tab_id: TabId) -> Option<(PaneId, u16)> {
        Server::clear_beside(self, tab_id)
    }
    fn side_panel_spare(&self, tab_id: TabId) -> bool {
        Server::spare_beside(self, tab_id).is_some() && !self.looks_beside(tab_id)
    }
    fn beside(&self, tab_id: TabId) -> Option<crate::diff::in_place::Beside> {
        Server::beside(self, tab_id)
    }
    fn take_side_panel(
        &mut self,
        tab_id: TabId,
        tool: &str,
        command: Vec<String>,
        client: Option<ClientId>,
    ) -> Option<anyhow::Result<PaneId>> {
        Server::take_side_panel(self, tab_id, tool, command, client)
    }
    fn keep_width(&mut self, pane: PaneId, keep: u16) {
        Server::keep_width(self, pane, keep)
    }
    fn runs_view(&self, pane: PaneId) -> bool {
        Server::runs_view(self, pane)
    }
    fn runs_tool(&self, pane: PaneId) -> bool {
        Server::runs_tool(self, pane)
    }
    fn close_only_pane(&mut self, pane: PaneId, keep_tab: bool) {
        Server::close_only_pane(self, pane, keep_tab)
    }
    fn go_to_tab(&mut self, client: ClientId, tab: TabId) {
        Server::go_to_tab(self, client, tab)
    }
    fn in_front_of(&self, parked: PaneId) -> Option<PaneId> {
        Server::in_front_of(self, parked)
    }
    fn kill_pane(&mut self, pane: PaneId) {
        Server::kill_pane(self, pane)
    }
    fn message_shown(&self, client: ClientId) -> Option<String> {
        Server::message_shown(self, client)
    }
    fn open_code(&mut self, client: ClientId) {
        self.with(|p: &mut crate::code::serve::Code, ctx| p.open_code(ctx, client))
    }
    fn open_in_place(
        &mut self,
        pane: PaneId,
        tool: &str,
        command: Vec<String>,
        client: Option<ClientId>,
    ) -> anyhow::Result<PaneId> {
        Server::open_in_place(self, pane, tool, command, client)
    }
    fn parked(&self, pane: PaneId) -> bool {
        Server::parked(self, pane)
    }
    fn parked_of(&self, tool: PaneId) -> Option<PaneId> {
        Server::parked_of(self, tool)
    }
    fn say_for(&mut self, client: Option<ClientId>, text: &str, seconds: u64) {
        Server::say_for(self, client, text, seconds)
    }
    fn shown_in(&self, pane: PaneId) -> Option<String> {
        self.part::<crate::notes::serve::Notes>()
            .shown_in(self, pane)
    }
    fn tab_numbered(&self, n: usize) -> Option<TabId> {
        Server::tab_numbered(self, n)
    }
    fn tab_prs(&self, tab: TabId) -> Vec<TabPr> {
        Server::tab_prs(self, tab)
    }
    fn to_clipboard(&mut self, client: Option<ClientId>, text: &str) {
        Server::to_clipboard(self, client, text)
    }
    fn tool_for(&self, pane: PaneId) -> Option<PaneId> {
        Server::tool_for(self, pane)
    }
    fn unsay(&mut self, client: ClientId) {
        Server::unsay(self, client)
    }
    fn views_follow(&mut self, answered: Option<&str>) {
        Server::views_follow(self, answered)
    }

    fn mission_go_to_match(
        &mut self,
        client: crate::mux::server::ClientId,
        tab: crate::mux::TabId,
        pane: crate::mux::PaneId,
        text: &str,
    ) {
        Server::mission_go_to_match(self, client, tab, pane, text)
    }
    fn searchable_panes(&self) -> Vec<(crate::mux::PaneId, &crate::mux::server::PaneSlot)> {
        Server::searchable_panes(self)
    }

    fn beside_check(&mut self, tab: crate::mux::TabId) {
        Server::beside_check(self, tab)
    }
    fn notes_show(&mut self, tab: crate::mux::TabId) {
        self.with(|p: &mut crate::notes::serve::Notes, ctx| p.show(ctx, tab))
    }
    fn open_palette_with(
        &mut self,
        client: crate::mux::server::ClientId,
        front: Option<(crate::notes::socket::InFront, std::path::PathBuf)>,
    ) {
        Server::open_palette_with(self, client, front)
    }

    fn beside_done(&mut self, tab: crate::mux::TabId) {
        Server::beside_done(self, tab)
    }
    fn break_pane_to(
        &mut self,
        pane: crate::mux::PaneId,
        select: bool,
    ) -> anyhow::Result<crate::mux::TabId> {
        Server::break_pane_to(self, pane, select)
    }
    fn dir_of(&self, pane: crate::mux::PaneId) -> Option<std::path::PathBuf> {
        Server::dir_of(self, pane)
    }
    fn dirty_everywhere(&mut self, tab: crate::mux::TabId) {
        Server::dirty_everywhere(self, tab)
    }
    fn go_to_pane(&mut self, client: crate::mux::server::ClientId, pane: crate::mux::PaneId) {
        Server::go_to_pane(self, client, pane)
    }
    fn pane_count(&self, tab: crate::mux::TabId) -> usize {
        Server::pane_count(self, tab)
    }
    fn pane_marked(&self, pane: crate::mux::PaneId, name: &str) -> bool {
        Server::pane_marked(self, pane, name)
    }
    fn pane_tab(&self, pane: crate::mux::PaneId) -> Option<crate::mux::TabId> {
        Server::pane_tab(self, pane)
    }
    fn relayout(&mut self, tab_id: crate::mux::TabId) {
        Server::relayout(self, tab_id)
    }
    fn set_pane_opt(&mut self, pane: crate::mux::PaneId, name: &str, value: Option<&str>) {
        Server::set_pane_opt(self, pane, name, value)
    }
    fn tab_opt(&self, tab: crate::mux::TabId, name: &str) -> Option<String> {
        Server::tab_opt(self, tab, name)
    }
    fn tab_to_end(&mut self, tab: crate::mux::TabId) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| this.tab_to_end(ctx, tab))
    }
    fn take_out(&mut self, pane: crate::mux::PaneId) -> Option<crate::mux::TabId> {
        Server::take_out(self, pane)
    }

    fn checkout_of_pr(&self, pr: &crate::tabs::prs::TabPr) -> Result<std::path::PathBuf, String> {
        Server::checkout_of_pr(self, pr)
    }
    fn tab_picked_pr_elsewhere(&self, tab: crate::mux::TabId) -> Option<crate::tabs::prs::TabPr> {
        Server::tab_picked_pr_elsewhere(self, tab)
    }
    fn tool_beside(&mut self, client: crate::mux::server::ClientId, beside: bool) {
        Server::tool_beside(self, client, beside)
    }

    fn act(&mut self, id: crate::mux::server::ClientId, action: crate::mux::keys::Action) {
        Server::act(self, id, action)
    }
    fn front(&mut self, client: crate::mux::server::ClientId, tabs: &[crate::mux::TabId]) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| this.front(ctx, client, tabs))
    }
    fn mission_redraw(&mut self) {
        Server::mission_redraw(self)
    }
    fn open_mission(
        &mut self,
        client: crate::mux::server::ClientId,
        how: crate::mission::serve::Opening,
    ) {
        Server::open_mission(self, client, how)
    }
    fn open_work_tab(
        &mut self,
        client: crate::mux::server::ClientId,
        dir: &std::path::Path,
        work: crate::work::tab::Work,
        opened: crate::mux::server::Opened,
    ) -> Option<crate::mux::TabId> {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.open_work_tab(ctx, client, dir, work, opened)
        })
    }
    fn own_width(&self, tab: crate::mux::TabId) -> Option<Option<u16>> {
        Server::own_width(self, tab)
    }
    fn press(&mut self, pane: crate::mux::PaneId, presses: Vec<crate::agent::screen::Press>) {
        Server::press(self, pane, presses)
    }
    fn prompt_of(&self, tab: crate::mux::TabId) -> Option<crate::agent::screen::Prompt> {
        Server::prompt_of(self, tab)
    }
    fn rename_tab(&mut self, client: crate::mux::server::ClientId, tab: crate::mux::TabId) {
        Server::rename_tab(self, client, tab)
    }
    fn select_tab(&mut self, session: &str, tab: crate::mux::TabId) {
        Server::select_tab(self, session, tab)
    }
    fn set_own_width(&mut self, tab: crate::mux::TabId, cap: Option<Option<u16>>) {
        Server::set_own_width(self, tab, cap)
    }
    fn sidebar_pick_repo(&mut self, client: crate::mux::server::ClientId) {
        Server::sidebar_pick_repo(self, client)
    }
    fn sidebar_select_start(&mut self, client: crate::mux::server::ClientId) {
        Server::sidebar_select_start(self, client)
    }
    fn sidebar_set_repo(&mut self, session: &str, repo: Option<std::path::PathBuf>) {
        Server::sidebar_set_repo(self, session, repo)
    }
    fn sidebar_set_width(&mut self, session: &str, width: Option<i32>) -> bool {
        Server::sidebar_set_width(self, session, width)
    }
    fn sidebar_to_notices(&mut self, client: crate::mux::server::ClientId) {
        Server::sidebar_to_notices(self, client)
    }
    fn sidebar_trail_menu(&mut self, client: crate::mux::server::ClientId, session: &str) {
        Server::sidebar_trail_menu(self, client, session)
    }
    fn sidebar_views_menu(&mut self, client: crate::mux::server::ClientId) {
        Server::sidebar_views_menu(self, client)
    }
    fn switch_client(&mut self, id: crate::mux::server::ClientId, session: &str) {
        Server::switch_client(self, id, session)
    }
    fn tab_at_end(
        &mut self,
        client: crate::mux::server::ClientId,
        dir: &std::path::Path,
        command: Vec<String>,
        opened: crate::mux::server::Opened,
    ) -> Option<crate::mux::TabId> {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.tab_at_end(ctx, client, dir, command, opened)
        })
    }
    fn tip_was_seen(&mut self, name: &str) -> bool {
        Server::tip_was_seen(self, name)
    }

    fn kill_tab(&mut self, tab: crate::mux::TabId) {
        Server::kill_tab(self, tab)
    }
    fn set_pin(&mut self, tab: crate::mux::TabId, pin: bool) {
        Server::set_pin(self, tab, pin)
    }
    fn write_reminder(&mut self, tab: crate::mux::TabId, reminder: Option<(i64, &str)>) {
        Server::write_reminder(self, tab, reminder)
    }

    fn name_all_tabs(&mut self) {
        Server::name_all_tabs(self)
    }
    fn tab_pr(&self, tab: crate::mux::TabId) -> Option<u64> {
        Server::tab_pr(self, tab)
    }
    fn tab_pr_repo(&self, tab: crate::mux::TabId) -> Option<crate::integrations::github::Repo> {
        Server::tab_pr_repo(self, tab)
    }

    fn drop_finished_tab_prs(&mut self, done: &dyn Fn(&crate::tabs::prs::TabPr) -> bool) {
        Server::drop_finished_tab_prs(self, done)
    }

    fn ask_items(
        &mut self,
        client: crate::mux::server::ClientId,
        repo: std::path::PathBuf,
        notes: std::path::PathBuf,
        note: String,
    ) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.ask_items(ctx, client, repo, notes, note)
        })
    }
    fn ask_pr(&mut self, client: crate::mux::server::ClientId, found: crate::work::serve::Found) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| this.ask_pr(ctx, client, found))
    }
    fn ask_shaping(
        &mut self,
        client: crate::mux::server::ClientId,
        found: crate::work::serve::Found,
    ) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.ask_shaping(ctx, client, found)
        })
    }
    fn ask_which_items(
        &mut self,
        client: crate::mux::server::ClientId,
        title: String,
        items: Vec<crate::work::shape_note::Item>,
        selected: Vec<bool>,
        query: String,
    ) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.ask_which_items(ctx, client, title, items, selected, query)
        })
    }
    fn autopilot_box_again(
        &mut self,
        client: crate::mux::server::ClientId,
        fields: crate::autopilot::settings_box::Fields,
        was: crate::autopilot::settings_box::Fields,
        problem: String,
        focus: crate::autopilot::settings_box::Part,
    ) {
        self.with(|this: &mut crate::autopilot::Autopilot, ctx| {
            this.box_again(ctx, client, fields, was, problem, focus)
        })
    }
    fn autopilot_box_open(
        &mut self,
        client: crate::mux::server::ClientId,
        fields: crate::autopilot::settings_box::Fields,
        was: crate::autopilot::settings_box::Fields,
        context: crate::autopilot::settings_box::Context,
        focus: crate::autopilot::settings_box::Part,
    ) {
        self.with(|this: &mut crate::autopilot::Autopilot, ctx| {
            this.box_open(ctx, client, fields, was, context, focus)
        })
    }
    fn autopilot_box_write(
        &mut self,
        client: crate::mux::server::ClientId,
        fields: crate::autopilot::settings_box::Fields,
        was: crate::autopilot::settings_box::Fields,
    ) {
        self.with(|this: &mut crate::autopilot::Autopilot, ctx| {
            this.box_write(ctx, client, fields, was)
        })
    }
    fn autopilot_works(&self, note: &str) -> bool {
        self.part::<crate::autopilot::Autopilot>().works(note)
    }
    fn autopilot_write_checked(
        &mut self,
        fields: &crate::autopilot::settings_box::Fields,
        was: &crate::autopilot::settings_box::Fields,
        checked: crate::autopilot::serve::Checked,
    ) -> Result<String, String> {
        self.with(|this: &mut crate::autopilot::Autopilot, ctx| {
            this.write_checked(ctx, fields, was, checked)
        })
    }
    fn open_ticket_tabs(
        &mut self,
        client: crate::mux::server::ClientId,
        repo: &std::path::Path,
        tickets: &[String],
    ) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.open_ticket_tabs(ctx, client, repo, tickets)
        })
    }
    fn review_tab(
        &mut self,
        client: crate::mux::server::ClientId,
        repo: std::path::PathBuf,
        number: u64,
        title: Option<String>,
    ) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.review_tab(ctx, client, repo, number, title)
        })
    }
    fn say_draft(&mut self, client: crate::mux::server::ClientId, number: u64) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.say_draft(ctx, client, number)
        })
    }
    fn shape_items_of(
        &mut self,
        client: crate::mux::server::ClientId,
        notes: std::path::PathBuf,
        note: String,
    ) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.shape_items_of(ctx, client, notes, note)
        })
    }
    fn work_item_box(
        &mut self,
        client: crate::mux::server::ClientId,
        open: crate::work::serve::ItemOpen,
        chosen: Option<usize>,
    ) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.item_box(ctx, client, open, chosen)
        })
    }
    fn work_on_tickets(
        &mut self,
        client: crate::mux::server::ClientId,
        found: crate::work::serve::Found,
    ) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| {
            this.on_tickets(ctx, client, found)
        })
    }

    fn autopilot_menu(&mut self, client: crate::mux::server::ClientId) {
        self.with(|this: &mut crate::autopilot::Autopilot, ctx| this.menu(ctx, client))
    }
    fn autopilot_put_next(
        &mut self,
        client: crate::mux::server::ClientId,
        note: String,
        line: usize,
        expected: Option<String>,
    ) {
        self.with(|this: &mut crate::autopilot::Autopilot, ctx| {
            this.put_next(ctx, client, note, line, expected)
        })
    }
    fn autopilot_switch_note(&mut self, client: crate::mux::server::ClientId, note: String) {
        self.with(|this: &mut crate::autopilot::Autopilot, ctx| this.switch_note(ctx, client, note))
    }
    fn dirty_session(&mut self, name: &str) {
        Server::dirty_session(self, name)
    }
    fn notices_last(&mut self, session: &str) {
        Server::notices_last(self, session)
    }
    fn session_mut(&mut self, name: &str) -> Option<&mut crate::mux::server::Session> {
        Server::session_mut(self, name)
    }
    fn session_of_tab(&self, tab: crate::mux::TabId) -> Option<&crate::mux::server::Session> {
        Server::session_of_tab(self, tab)
    }

    fn autopilot_work_note(
        &mut self,
        client: crate::mux::server::ClientId,
        repo: &std::path::Path,
        note: String,
    ) {
        self.with(|this: &mut crate::autopilot::Autopilot, ctx| {
            this.work_note(ctx, client, repo, note)
        })
    }

    fn away_now(&self) -> bool {
        Server::away_now(self)
    }
    fn land_as_set(&mut self, tab: crate::mux::TabId) {
        Server::land_as_set(self, tab)
    }
    fn led_to(&mut self, source: &str, id: &str, occurrence: Option<i64>, words: &str) {
        Server::led_to(self, source, id, occurrence, words)
    }
    fn mission_ran(
        &mut self,
        client: crate::mux::server::ClientId,
        label: &str,
        ran: crate::mission::serve::Ran,
    ) {
        Server::mission_ran(self, client, label, ran)
    }
    fn notices_put_away(&mut self, source: &str, items: Vec<crate::items::Item>) {
        Server::notices_put_away(self, source, items)
    }
    fn tab_in_front(&self, tab: crate::mux::TabId) -> bool {
        Server::tab_in_front(self, tab)
    }

    fn landing_view(&mut self, keep: bool) -> Option<crate::items::ViewData> {
        Server::landing_view(self, keep)
    }

    fn command(
        &mut self,
        args: &[String],
        cwd: &std::path::Path,
        pane: Option<&str>,
        stdin: Option<&[u8]>,
        by_hand: bool,
    ) -> crate::mux::server::Reply {
        Server::command(self, args, cwd, pane, stdin, by_hand)
    }
    fn in_place_of_last(&mut self, client: crate::mux::server::ClientId) {
        Server::in_place_of_last(self, client)
    }
    fn mission_close(&mut self, client: crate::mux::server::ClientId) {
        Server::mission_close(self, client)
    }
    fn mission_open(&self, client: crate::mux::server::ClientId) -> bool {
        Server::mission_open(self, client)
    }
    fn reopens_with(&mut self, client: crate::mux::server::ClientId, reopen: crate::ui::Reopen) {
        Server::reopens_with(self, client, reopen)
    }

    fn open_palette(&mut self, client: crate::mux::server::ClientId) {
        Server::open_palette(self, client)
    }
}

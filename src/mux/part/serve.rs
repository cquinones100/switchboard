//! The parts on the server: the registry's tick, events, handover and
//! commands run, and `Server` as the one `Ctx`, each of its methods
//! answered from the server's own state or the part that keeps it.

use super::super::{Direction, PaneId, TabId};
use super::*;
use crate::agent::State;
use crate::mission::MissionState;
use crate::mux::input::PaneModes;
use crate::mux::server::{Client, ClientId, Event, Opened, PaneSlot, Server, Session, Tab};
use crate::mux::upgrade::Handover;
use crate::settings::Key;
use crate::sidebar::Sidebar;
use crate::tabs::TabNames;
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

/// `Ctx`'s methods that are the server's own of the same name, written as a
/// line each: `fn name(arg: T) -> R;` calls `Server::name(self, arg)`.
macro_rules! forward {
    (&self: $($(#[$a:meta])* fn $n:ident($($x:ident: $t:ty),* $(,)?) $(-> $r:ty)?;)*) => {
        $($(#[$a])* fn $n(&self, $($x: $t),*) $(-> $r)? {
            Server::$n(self, $($x),*)
        })*
    };
    (&mut self: $($(#[$a:meta])* fn $n:ident($($x:ident: $t:ty),* $(,)?) $(-> $r:ty)?;)*) => {
        $($(#[$a])* fn $n(&mut self, $($x: $t),*) $(-> $r)? {
            Server::$n(self, $($x),*)
        })*
    };
}

impl Ctx for Server {
    fn side_panel_spare(&self, tab_id: TabId) -> bool {
        self.has_room_beside(tab_id)
            && !self.looks_beside(tab_id)
            && !(self.app_makes_room(tab_id) && self.app_view_beside(tab_id))
    }

    fn parts(&self) -> &Parts {
        &self.parts
    }

    fn parts_mut(&mut self) -> &mut Parts {
        &mut self.parts
    }

    fn queue(&self) -> mpsc::UnboundedSender<Event> {
        self.tx.clone()
    }

    fn handle(&mut self, event: Event) {
        Server::handle(self, event);
    }

    fn persist_tick(&mut self) {
        crate::mux::persist::tick(self);
    }

    fn agents(&self) -> &crate::agent::Agents {
        &self.agents
    }

    fn agents_mut(&mut self) -> &mut crate::agent::Agents {
        &mut self.agents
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

    fn app_view_shown(
        &self,
        client: ClientId,
    ) -> Option<(&crate::mux::native::wire::Viewed, bool)> {
        let view = self.app_view(client)?;
        Some((&view.shown, self.app_view_has_keys(client)))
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
        self.native_keys_changed();
    }

    fn client_mut(&mut self, id: ClientId) -> Option<&mut Client> {
        self.clients.get_mut(&id)
    }

    fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.get(&id)
    }

    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.get_mut(&id)
    }

    fn facts(&self) -> &crate::facts::Facts {
        &self.part::<crate::sources::Sources>().facts
    }

    fn sidebar_row(&self, pane: PaneId) -> Option<&crate::sidebar::PaneRead> {
        self.part::<Sidebar>().panes.get(&pane)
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

    fn autopilot_mode(&self) -> crate::autopilot::Mode {
        match self.parts.try_get::<crate::autopilot::Autopilot>() {
            Some(autopilot) => autopilot.mode.clone(),
            None => crate::autopilot::Mode::read(&crate::paths::state_dir()),
        }
    }

    fn autopilot(&self) -> &crate::autopilot::Autopilot {
        self.part::<crate::autopilot::Autopilot>()
    }

    fn sessions(&self) -> &[Session] {
        &self.sessions
    }

    fn tabs(&self) -> &HashMap<TabId, Tab> {
        &self.tabs
    }

    fn ask_close_offered(
        &mut self,
        client: ClientId,
        tab: TabId,
        asked: crate::ui::close_offer::Asked,
    ) {
        self.open_close_question(client, tab, asked);
    }

    fn mission_worktrees_removed(&mut self) {
        self.part_mut::<MissionState>()
            .revived
            .retain(|r| r.tree.is_dir());
        self.mission_worktrees(true);
        self.mission_revived(true);
    }

    fn pick_dir_boxed(&mut self, client: ClientId, title: &str, then: Then1<PathBuf>) {
        self.with(|w: &mut crate::work::serve::StartWork, ctx| {
            w.pick_dir_for(ctx, client, title, then)
        });
    }

    fn open(&mut self, client: ClientId, overlay: Box<dyn Overlay>, then: Option<Then>) {
        let then = then.map(|f| -> crate::ui::Then {
            Box::new(move |server: &mut Server, client, outcome| f(server, client, outcome))
        });
        Server::open(self, client, overlay, then);
    }

    fn tab_branch(&self, tab: TabId) -> Option<String> {
        self.part::<TabNames>()
            .shown
            .get(&tab)
            .and_then(|s| s.branch.clone())
    }

    fn tab_ticket_at(&self, tab: TabId, dir: &std::path::Path) -> Option<crate::tickets::Ticket> {
        self.part::<crate::views::Views>()
            .tab_ticket_at(self, tab, dir)
    }

    fn ticket_short_any(&self, tab: TabId) -> Option<String> {
        crate::views::Views::ticket_short_by(self, tab, true)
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

    fn remote_dialog(&self, pane: PaneId) -> Option<crate::agent::screen::Dialog> {
        self.part::<crate::remote::serve::Remote>()
            .opening_dialog(self, pane)
    }

    fn remote_stoppable(&self, pane: PaneId) -> Result<(), String> {
        self.part::<crate::remote::serve::Remote>()
            .stoppable(self, pane)
    }

    fn remote_unread(&self, pane: PaneId) -> bool {
        self.part::<crate::remote::serve::Remote>()
            .unread(self, pane)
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

    fn usage_slots_changed(&mut self) {
        self.with(|u: &mut crate::usage::Usage, ctx| u.slots_changed(ctx))
    }

    fn calendar_needs_tab(&mut self) -> bool {
        self.part_mut::<crate::day::Day>().calendar_needs_tab()
    }
    fn open_note(&mut self, client: ClientId, rel: &str) {
        self.with(|p: &mut crate::notes::serve::Notes, ctx| p.open_note(ctx, client, rel))
    }

    fn open_code(&mut self, client: ClientId) {
        self.with(|p: &mut crate::code::serve::Code, ctx| p.open_code(ctx, client))
    }
    fn shown_in(&self, pane: PaneId) -> Option<String> {
        self.part::<crate::notes::serve::Notes>()
            .shown_in(self, pane)
    }
    fn notes_show(&mut self, tab: crate::mux::TabId) {
        self.with(|p: &mut crate::notes::serve::Notes, ctx| p.show(ctx, tab))
    }
    fn tab_to_end(&mut self, tab: crate::mux::TabId) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| this.tab_to_end(ctx, tab))
    }
    fn front(&mut self, client: crate::mux::server::ClientId, tabs: &[crate::mux::TabId]) {
        self.with(|this: &mut crate::work::serve::StartWork, ctx| this.front(ctx, client, tabs))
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

    forward! { &self:
        fn beside(tab_id: TabId) -> Option<crate::diff::in_place::Beside>;
        fn send_later(after: Duration, event: Event);
        fn pane_own_dir(id: PaneId) -> Option<PathBuf>;
        fn session(name: &str) -> Option<&Session>;
        fn tab_number(tab: TabId) -> usize;
        fn tab_label_without_pr_title(tab: TabId) -> String;
        fn prompt_shown(pane: PaneId) -> bool;
        fn agent_json(pane: PaneId) -> serde_json::Value;
        fn sidebar_focused(session: &str) -> bool;
        fn sidebar_all_tabs() -> Vec<crate::sidebar::TabModel>;
        fn latest_client() -> Option<ClientId>;
        fn own_view_in_front(client: ClientId) -> Option<&str>;
        fn is_off_the_app(pane: PaneId) -> bool;
        fn pane_dir(pane: PaneId) -> Option<PathBuf>;
        fn view_dir(tab: TabId, pane: PaneId) -> crate::mux::pane_dir::ViewDir;
        fn tab_dirs(tab: TabId) -> Vec<PathBuf>;
        fn tab_claude_pane(tab: TabId) -> Option<PaneId>;
        fn tab_path(tab: TabId) -> Option<&std::path::Path>;
        fn tab_current_pr(tab: TabId) -> Option<crate::tabs::prs::TabPr>;
        fn tab_current_pr_elsewhere(tab: TabId) -> Option<crate::tabs::prs::TabPr>;
        fn tab_pr_facts(pr: &crate::tabs::prs::TabPr) -> Option<&crate::facts::PrFacts>;
        fn pr_body_held(url: &str) -> Option<String>;
        fn ticket_held(id: &str) -> Option<&serde_json::Value>;
        fn away() -> bool;
        fn pane_dir_as_said(pane: PaneId) -> Option<PathBuf>;
        fn pane_own_dir_as_said(pane: PaneId) -> Option<PathBuf>;
        fn tab_panes(tab: TabId) -> Vec<PaneId>;
        fn current_pane(id: ClientId) -> Option<PaneId>;
        fn typed_pane(id: ClientId) -> Option<PaneId>;
        fn runs_claude(pane: PaneId) -> bool;
        fn tab_own_name(tab: TabId) -> Option<&str>;
        fn pane_colors() -> crate::mux::terminal::Colors;
        fn picture_cell() -> (u16, u16);
        fn is_notices_tab(tab: TabId) -> bool;
        fn panes_with_parked(tab: TabId) -> Vec<PaneId>;
        fn tab_agent(tab: TabId) -> Option<State>;
        fn tab_label(tab: TabId) -> String;
        fn in_front_of(parked: PaneId) -> Option<PaneId>;
        fn runs_view(pane: PaneId) -> bool;
        fn runs_tool(pane: PaneId) -> bool;
        fn message_shown(client: ClientId) -> Option<String>;
        fn parked(pane: PaneId) -> bool;
        fn parked_of(tool: PaneId) -> Option<PaneId>;
        fn tab_numbered(n: usize) -> Option<TabId>;
        fn tab_prs(tab: TabId) -> Vec<TabPr>;
        fn tool_for(pane: PaneId) -> Option<PaneId>;
        fn searchable_panes() -> Vec<(PaneId, &PaneSlot)>;
        fn dir_of(pane: PaneId) -> Option<std::path::PathBuf>;
        fn pane_count(tab: TabId) -> usize;
        fn pane_marked(pane: PaneId, name: &str) -> bool;
        fn pane_tab(pane: PaneId) -> Option<TabId>;
        fn tab_opt(tab: TabId, name: &str) -> Option<String>;
        fn checkout_of_pr(pr: &crate::tabs::prs::TabPr) -> Result<std::path::PathBuf, String>;
        fn tab_picked_pr_elsewhere(tab: TabId) -> Option<crate::tabs::prs::TabPr>;
        fn own_width(tab: TabId) -> Option<Option<u16>>;
        fn prompt_of(tab: TabId) -> Option<crate::agent::screen::Prompt>;
        fn tab_pr(tab: TabId) -> Option<u64>;
        fn tab_pr_repo(tab: TabId) -> Option<crate::integrations::github::Repo>;
        fn session_of_tab(tab: TabId) -> Option<&Session>;
        fn away_now() -> bool;
        fn tab_in_front(tab: TabId) -> bool;
        fn tab_on_screen(tab: TabId) -> bool;
        fn app_makes_room(tab_id: TabId) -> bool;
        fn mission_in_front(client: ClientId) -> bool;
    }

    forward! { &mut self:
        fn keep_closed_pin(pin: crate::tabs::pins::Pin);
        fn next_free_number() -> usize;
        fn closed_pin_list() -> Vec<crate::tabs::pins::Pin>;
        fn let_go_pins(numbers: Vec<usize>);
        fn give_pin_back(tab: TabId, closed: Option<i64>, session: Option<&str>, name: &str, path: Option<&std::path::Path>);
        fn drop_closed_pin(closed: Option<i64>, session: Option<&str>, name: &str, path: Option<&std::path::Path>);
    }

    forward! { &mut self:
        fn notice_history_read(read: BTreeMap<String, Vec<crate::sidebar::history::Entry>>);
        fn redraw_everywhere();
        fn settings_reloaded(first: bool, land_changed: bool);
        fn tab_lookup(answer: crate::tabs::names::Answer);
        fn sources_tick();
        fn source_answer(answer: crate::sources::serve::Answer);
        fn sidebar_tick();
        fn sidebar_event(event: crate::sidebar::SidebarEvent);
        fn restore_layout_read(read: crate::mux::persist::LayoutRead);
        fn mission_tick();
        fn mission_event(event: crate::mission::MissionEvent);
        fn statusline_tick();
        fn unprompted_tick();
        fn agent_seen(tab: TabId);
        fn native_later(event: crate::mux::native::notices::Later);
        fn native_view_drawn(drawn: crate::mux::native::views::Drawn);
        fn frontends_pictures_named();
        fn ui_event(event: crate::ui::UiEvent);
        fn upgrade_event(event: crate::mux::upgrade::UpgradeEvent);
        fn spawn_pane(
            tab: TabId,
            cwd: Option<PathBuf>,
            command: Option<Vec<String>>,
            cols: u16,
            rows: u16,
        ) -> anyhow::Result<PaneId>;
        fn say(client: Option<ClientId>, text: &str);
        fn type_into_claude(pane: PaneId, presses: Vec<crate::agent::screen::Press>);
        fn sidebar_leave(session: &str);
        fn about_next(client: ClientId, tab: TabId);
        fn respawn_checked(leaving: crate::mux::respawn::Leaving, found: Result<(), String>) -> Result<(), String>;
        fn replace_program(pane: PaneId, command: Option<Vec<String>>) -> anyhow::Result<()>;
        fn frontends_event(event: crate::mux::frontends::FrontendsEvent);
        fn frontend_job_over(job: switchboard_protocol::JobId, came: Result<String, String>);
        fn option_finished(done: crate::remote::options::Finished);
        fn tip(name: &str, client: Option<ClientId>) -> bool;
        fn mission_changed();
        fn close_overlays(client: ClientId, kind: &str);
        fn unpark_beside(parked: PaneId) -> bool;
        fn focus_pane(pane: PaneId);
        fn comes_to_the_app(pane: PaneId) -> bool;
        fn shows_again(client: ClientId, pane: PaneId) -> bool;
        fn leave_copy(pane: PaneId);
        fn mission_go(client: ClientId, tab: TabId);
        fn new_tab(
            session: &str,
            cwd: Option<PathBuf>,
            command: Option<Vec<String>>,
            name: Option<String>,
            opened: Opened,
        ) -> anyhow::Result<(TabId, PaneId)>;
        fn mission_note(client: ClientId, note: String);
        fn own_view_shown(client: ClientId) -> Option<(crate::mission::views::View, Option<usize>)>;
        fn set_notices(source: &str, items: Vec<crate::items::Item>);
        fn set_tab_opt(tab: TabId, name: &str, value: Option<&str>);
        fn pass_graphics(tab: TabId, commands: Vec<Vec<u8>>);
        fn dirty_tab(tab: TabId);
        fn type_into(pane: PaneId, encode: &dyn Fn(&PaneModes) -> Vec<u8>);
        fn name_tab(tab_id: TabId);
        fn split(
            target: PaneId,
            side: Direction,
            cwd: Option<PathBuf>,
            command: Option<Vec<String>>,
            percent: Option<u16>,
            background: bool,
        ) -> anyhow::Result<PaneId>;
        fn notice_history_mark(
            source: &str,
            id: &str,
            how: crate::sidebar::history::Sidebar,
            late: bool,
        );
        fn notices_dismissed(source: &str, id: Option<&str>);
        fn clear_beside(tab_id: TabId) -> Option<(PaneId, u16)>;
        fn close_only_pane(pane: PaneId, keep_tab: bool);
        fn go_to_tab(client: ClientId, tab: TabId);
        fn kill_pane(pane: PaneId);
        fn open_in_place(
            pane: PaneId,
            tool: &str,
            command: Vec<String>,
            client: Option<ClientId>,
        ) -> anyhow::Result<PaneId>;
        fn take_side_panel(
            tab_id: TabId,
            tool: &str,
            command: Vec<String>,
            client: Option<ClientId>,
        ) -> Option<anyhow::Result<PaneId>>;
        fn keep_width(pane: PaneId, keep: u16);
        fn say_for(client: Option<ClientId>, text: &str, seconds: u64);
        fn say_as(client: Option<ClientId>, text: &str, seconds: u64, kind: &'static str);
        fn to_clipboard(client: Option<ClientId>, text: &str);
        fn unsay(client: ClientId);
        fn views_follow(answered: Option<&str>);
        fn mission_go_to_match(client: ClientId, tab: TabId, pane: PaneId, text: &str);
        fn page_again(pane: PaneId);
        fn beside_check(tab: TabId);
        fn open_palette_with(
            client: ClientId,
            front: Option<crate::ui::palette::Answered>,
        );
        fn native_answered(
            client: ClientId,
            asked_for: crate::mux::native::InFront,
            answered: Option<crate::ui::palette::Answered>,
        );
        fn beside_done(tab: TabId);
        fn break_pane_to(pane: PaneId, select: bool) -> anyhow::Result<TabId>;
        fn dirty_everywhere(tab: TabId);
        fn go_to_pane(client: ClientId, pane: PaneId);
        fn relayout(tab_id: TabId);
        fn set_pane_opt(pane: PaneId, name: &str, value: Option<&str>);
        fn take_out(pane: PaneId) -> Option<TabId>;
        fn tool_beside(client: ClientId, beside: bool);
        fn act(id: ClientId, action: crate::mux::keys::Action);
        fn open_app_view(
            client: ClientId,
            tab: TabId,
            pane: PaneId,
            ticket: Option<String>,
        ) -> bool;
        fn close_app_view(client: ClientId, tab: TabId, named: Option<&str>) -> bool;
        fn uncover(client: ClientId, pane: PaneId) -> bool;
        fn app_views_on_ticket(tab: TabId, ticket: Option<&str>) -> Vec<ClientId>;
        fn app_view_runs(client: ClientId, offer: &str);
        fn app_views_read(file: &std::path::Path);
        fn mission_redraw();
        fn open_mission(client: ClientId, how: crate::mission::serve::Opening);
        fn press(pane: PaneId, presses: Vec<crate::agent::screen::Press>);
        fn rename_tab(client: ClientId, tab: TabId);
        fn select_tab(session: &str, tab: TabId);
        fn set_own_width(tab: TabId, cap: Option<Option<u16>>);
        fn sidebar_pick_repo(client: ClientId);
        fn sidebar_select_start(client: ClientId);
        fn sidebar_set_repo(session: &str, repo: Option<std::path::PathBuf>);
        fn sidebar_set_width(session: &str, width: Option<i32>) -> bool;
        fn sidebar_to_notices(client: ClientId);
        fn sidebar_trail_menu(client: ClientId, session: &str);
        fn sidebar_views_menu(client: ClientId);
        fn switch_client(id: ClientId, session: &str);
        fn tip_was_seen(name: &str) -> bool;
        fn kill_tab(tab: TabId);
        fn set_pin(tab: TabId, pin: bool);
        fn write_reminder(tab: TabId, reminder: Option<(i64, &str)>);
        fn name_all_tabs();
        fn drop_finished_tab_prs(done: &dyn Fn(&crate::tabs::prs::TabPr) -> bool);
        fn dirty_session(name: &str);
        fn notices_last(session: &str);
        fn session_mut(name: &str) -> Option<&mut Session>;
        fn land_as_set(tab: TabId);
        fn led_to(source: &str, id: &str, occurrence: Option<i64>, words: &str);
        fn mission_ran(client: ClientId, label: &str, ran: crate::mission::serve::Ran);
        fn notices_put_away(source: &str, items: Vec<crate::items::Item>);
        fn landing_view(keep: bool) -> Option<crate::items::ViewData>;
        fn command(
            args: &[String],
            cwd: &std::path::Path,
            pane: Option<&str>,
            stdin: Option<&[u8]>,
            by_hand: bool,
        ) -> crate::mux::server::Reply;
        fn in_place_of_last(client: ClientId);
        fn mission_close(client: ClientId);
        fn reopens_with(client: ClientId, reopen: crate::ui::Reopen);
        fn open_palette(client: ClientId);
    }
}

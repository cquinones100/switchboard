//! The server's parts: each feature the server runs (the merge queue, the
//! coordinator, the phone app's watchers, ...) is a `Part`, kept in the
//! server's registry (`Parts`), which ticks each one, hands each its own
//! events and asks each for its handover, so a new part is one type and one
//! line in `registry` rather than a field, a tick call, an `Event` variant
//! and a dispatch arm of its own.
//!
//! A part reaches the server only through a `Ctx`, a narrow set of what the
//! server lets a part do (its panes, tabs and clients, saying something,
//! drawing again, sending itself an event later), shaped like plugin-api's
//! `Host`; `Server` is the one `Ctx`. While a part runs it is taken out of
//! the registry, so it holds `&mut self` and the `Ctx` at once; another
//! part is reached through the `Ctx` (`part`, `part_mut`, `with`), and a
//! part never reaches itself that way.
//!
//! A part's events come back as `Event::Part`, its type's id and the event,
//! sent through `To<P>` from a task off the server's, and handed to its
//! `on_event` as they arrive.

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, HashMap};
use std::marker::PhantomData;
use std::path::PathBuf;
use std::time::Duration;

use switchboard_plugin_api::{Manifest, PaletteCommand, When};
use tokio::sync::mpsc;

use super::{Direction, PaneId, TabId};
use crate::agent::State;
use crate::mux::server::{Client, ClientId, Event, Opened, PaneSlot, Session, Tab};
use crate::mux::upgrade::Handover;
use crate::tabs::prs::TabPr;
use crate::ui::windows::Window;
use crate::ui::{Outcome, Overlay};

/// One feature of the server, ticked and handed its events by the registry.
pub trait Part: Any + Send {
    /// Its name, for the server's log.
    fn name(&self) -> &'static str;

    /// Its share of the server's tick.
    fn on_tick(&mut self, _ctx: &mut dyn Ctx) {}

    /// One of its events, sent through `To<Self>`: the part downcasts it to
    /// the type it sent.
    fn on_event(&mut self, _ctx: &mut dyn Ctx, _event: Box<dyn Any + Send>) {}

    /// What it hands the build the server restarts on (src/mux/upgrade.rs),
    /// written into the handover's fields of its own.
    fn hand_over(&self, _handover: &mut Handover) {}

    /// What the build before handed it, once the panes and the layout are
    /// taken up.
    fn take_up(&mut self, _ctx: &mut dyn Ctx, _handover: &Handover) {}

    /// Just before the server execs the build it restarts on.
    fn before_exec(&mut self) {}

    /// A pane closed: what the part kept of it goes.
    fn pane_closed(&mut self, _pane: PaneId) {}

    /// Whether one of its events only sends what changed on to whoever
    /// watches, so the other parts hear nothing of it: two parts that each
    /// publish on a change would wake each other for good.
    fn only_tells(&self, _event: &(dyn Any + Send)) -> bool {
        false
    }

    /// Something changed in the workspace: after any event but a key and
    /// the part's own, and after Settings are read again.
    fn changed(&mut self, _ctx: &mut dyn Ctx) {}

    /// What it brings: the commands M-p lists and keys.json binds by their
    /// names (`Manifest::palette`), each with its key by default, which
    /// `run` runs.
    fn manifest() -> Manifest
    where
        Self: Sized,
    {
        Manifest::new("", "")
    }

    /// Its command `name`, pressed in a client whose current pane is
    /// `pane`.
    fn run(&mut self, _ctx: &mut dyn Ctx, _client: ClientId, _name: &str, _pane: Option<PaneId>) {}

    /// A part that keeps no state of its own: one made on the spot, so it
    /// is reached while it runs too, as the server's own methods it calls
    /// may reach it again.
    fn stateless() -> Option<Self>
    where
        Self: Sized,
    {
        None
    }
}

/// A part's slot in the registry: empty while the part runs.
struct Slot {
    id: TypeId,
    part: Option<Box<dyn Part>>,
    manifest: fn() -> Manifest,
}

/// The server's parts, in the order they tick, and what is waiting for
/// those running now.
#[derive(Default)]
pub struct Parts {
    slots: Vec<Slot>,
    /// Calls for a part that was running when they came (`notify`), run
    /// once it is back.
    pending: Vec<(TypeId, Run)>,
}

impl Parts {
    /// Adds a part, ticked after those added before it.
    pub fn add<P: Part>(&mut self, part: P) {
        self.slots.push(Slot {
            id: TypeId::of::<P>(),
            part: Some(Box::new(part)),
            manifest: P::manifest,
        });
    }

    /// The parts' ids in the order they tick.
    pub fn ids(&self) -> Vec<TypeId> {
        self.slots.iter().map(|s| s.id).collect()
    }

    fn slot(&self, id: TypeId) -> Option<&Slot> {
        self.slots.iter().find(|s| s.id == id)
    }

    fn slot_mut(&mut self, id: TypeId) -> Option<&mut Slot> {
        self.slots.iter_mut().find(|s| s.id == id)
    }

    /// Whether a part of this type is registered, running or not.
    pub fn has(&self, id: TypeId) -> bool {
        self.slot(id).is_some()
    }

    /// The calls waiting for a part that has just been put back.
    fn pending_for(&mut self, id: TypeId) -> Vec<Run> {
        let (now, later): (Vec<_>, Vec<_>) = std::mem::take(&mut self.pending)
            .into_iter()
            .partition(|(p, _)| *p == id);
        self.pending = later;
        now.into_iter().map(|(_, run)| run).collect()
    }

    /// A part, taken out to run: `None` when it isn't registered or runs.
    pub fn take(&mut self, id: TypeId) -> Option<Box<dyn Part>> {
        self.slot_mut(id)?.part.take()
    }

    /// A part put back after running.
    pub fn put(&mut self, part: Box<dyn Part>) {
        let id = (*part).type_id();
        if let Some(slot) = self.slot_mut(id) {
            slot.part = Some(part);
        }
    }

    pub fn only_tells(&self, id: TypeId, event: &(dyn Any + Send)) -> bool {
        self.get_dyn(id).is_some_and(|part| part.only_tells(event))
    }

    pub fn get_dyn(&self, id: TypeId) -> Option<&dyn Part> {
        self.slot(id)?.part.as_deref()
    }

    pub fn get_dyn_mut(&mut self, id: TypeId) -> Option<&mut dyn Part> {
        self.slot_mut(id)?.part.as_deref_mut()
    }

    /// A part by its type, `None` while it runs.
    pub fn try_get<P: Part>(&self) -> Option<&P> {
        let part: &dyn Any = self.get_dyn(TypeId::of::<P>())?;
        part.downcast_ref::<P>()
    }

    /// A part by its type to change, `None` while it runs.
    pub fn try_get_mut<P: Part>(&mut self) -> Option<&mut P> {
        let part: &mut dyn Any = self.get_dyn_mut(TypeId::of::<P>())?;
        part.downcast_mut::<P>()
    }

    /// A part by its type. Panics when it isn't registered, or is the part
    /// running now, which reaches itself through `self` instead.
    pub fn get<P: Part>(&self) -> &P {
        let Some(part) = self.get_dyn(TypeId::of::<P>()) else {
            // One with no state: nothing is kept, so nothing is leaked.
            return Box::leak(Box::new(P::stateless().unwrap_or_else(|| missing::<P>())));
        };
        let part: &dyn Any = part;
        part.downcast_ref::<P>()
            .expect("a part's slot holds its type")
    }

    pub fn get_mut<P: Part>(&mut self) -> &mut P {
        let part: &mut dyn Any = self
            .get_dyn_mut(TypeId::of::<P>())
            .unwrap_or_else(|| missing::<P>());
        part.downcast_mut::<P>()
            .expect("a part's slot holds its type")
    }
}

fn missing<P>() -> ! {
    panic!(
        "the part {} isn't in the registry, or reached itself while it runs\n{}",
        std::any::type_name::<P>(),
        std::backtrace::Backtrace::force_capture()
    )
}

/// Sends part `P` its events from off the server's task.
pub struct To<P> {
    tx: mpsc::UnboundedSender<Event>,
    part: PhantomData<fn() -> P>,
}

impl<P> Clone for To<P> {
    fn clone(&self) -> Self {
        To {
            tx: self.tx.clone(),
            part: PhantomData,
        }
    }
}

impl<P: Part> To<P> {
    pub fn new(tx: mpsc::UnboundedSender<Event>) -> To<P> {
        To {
            tx,
            part: PhantomData,
        }
    }

    /// The event as the server's queue takes it.
    pub fn event<E: Any + Send>(event: E) -> Event {
        Event::Part(TypeId::of::<P>(), Box::new(event))
    }

    pub fn send<E: Any + Send>(&self, event: E) {
        let _ = self.tx.send(Self::event(event));
    }
}

impl Event {
    /// An event for part `P`, as its task sends it on the server's queue.
    pub fn to<P: Part>(event: impl Any + Send) -> Event {
        To::<P>::event(event)
    }
}

/// What a part may ask of the server.
pub trait Ctx {
    /// The registry, for reaching another part (`part`, `part_mut`, `with`).
    fn parts(&self) -> &Parts;
    fn parts_mut(&mut self) -> &mut Parts;

    /// The server's queue, for a part's task to send to (`To::new`).
    fn queue(&self) -> mpsc::UnboundedSender<Event>;

    /// Handles an event now, as when it comes off the queue.
    fn handle(&mut self, event: Event);

    /// Sends an event after a wait.
    fn send_later(&self, after: Duration, event: Event);

    /// Every client drawn again.
    fn redraw_everywhere(&mut self);

    /// The number the next new tab takes: none an open tab has or a
    /// closed tab is pinned to.
    fn next_free_number(&mut self) -> usize;

    /// Every closed pinned tab, and those let go as their rows leave the
    /// Reopen view.
    fn closed_pin_list(&mut self) -> Vec<crate::tabs::pins::Pin>;
    fn let_go_pins(&mut self, numbers: Vec<usize>);

    /// A pinned tab closing: its number kept from new tabs (src/tabs/numbers.rs).
    fn keep_closed_pin(&mut self, pin: crate::tabs::pins::Pin);

    /// A tab reopened: the number it was pinned to given back, by its
    /// Claude session, else its name and directory.
    fn give_pin_back(
        &mut self,
        tab: TabId,
        closed: Option<i64>,
        session: Option<&str>,
        name: &str,
        path: Option<&std::path::Path>,
    );

    /// A closed tab removed from the Reopen view: its pin let go.
    fn drop_closed_pin(
        &mut self,
        closed: Option<i64>,
        session: Option<&str>,
        name: &str,
        path: Option<&std::path::Path>,
    );

    /// The core parts' ticks and events, run on the server once the part is
    /// back in the registry (`when_back`), since what they do reaches the
    /// multiplexer, which reaches them again.
    fn settings_reloaded(&mut self, first: bool, land_changed: bool);
    fn tab_lookup(&mut self, answer: crate::tabs::names::Answer);
    fn sources_tick(&mut self);
    fn source_answer(&mut self, answer: crate::sources::serve::Answer);
    fn sidebar_tick(&mut self);
    fn sidebar_event(&mut self, event: crate::sidebar::SidebarEvent);
    fn persist_tick(&mut self);
    fn restore_layout_read(&mut self, read: crate::mux::persist::LayoutRead);
    fn mission_tick(&mut self);
    fn mission_event(&mut self, event: crate::mission::MissionEvent);
    fn statusline_tick(&mut self);
    fn unprompted_tick(&mut self);
    fn agent_seen(&mut self, tab: TabId);
    fn native_later(&mut self, event: crate::mux::native::notices::Later);
    fn native_view_drawn(&mut self, drawn: crate::mux::native::views::Drawn);
    fn ui_event(&mut self, event: crate::ui::UiEvent);
    fn respawn_checked(
        &mut self,
        leaving: crate::mux::respawn::Leaving,
        found: Result<(), String>,
    ) -> Result<(), String>;
    fn upgrade_event(&mut self, event: crate::mux::upgrade::UpgradeEvent);

    /// The Claude panes' states and options (src/agent).
    fn agents(&self) -> &crate::agent::Agents;
    fn agents_mut(&mut self) -> &mut crate::agent::Agents;

    /// The notifications' history read from its files (src/sidebar/history.rs).
    fn notice_history_read(
        &mut self,
        read: std::collections::BTreeMap<String, Vec<crate::sidebar::history::Entry>>,
    );

    fn pane(&self, id: PaneId) -> Option<&PaneSlot>;
    fn pane_mut(&mut self, id: PaneId) -> Option<&mut PaneSlot>;
    /// A pane taken out of the server, for its owner to end.
    fn take_pane(&mut self, id: PaneId) -> Option<PaneSlot>;
    /// Starts a pane in `tab`: `command` (the login shell when `None`) in
    /// `cwd`.
    fn spawn_pane(
        &mut self,
        tab: TabId,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        cols: u16,
        rows: u16,
    ) -> anyhow::Result<PaneId>;
    /// The directory a pane's program is in.
    fn pane_own_dir(&self, id: PaneId) -> Option<PathBuf>;

    fn clients(&self) -> &BTreeMap<ClientId, Client>;
    fn clients_mut(&mut self) -> &mut BTreeMap<ClientId, Client>;
    /// The keys bound, as keys.json and the defaults make them.
    fn bindings(&self) -> &crate::mux::keys::Bindings;
    fn set_bindings(&mut self, bindings: crate::mux::keys::Bindings);
    fn client_mut(&mut self, id: ClientId) -> Option<&mut Client>;
    fn session(&self, name: &str) -> Option<&Session>;
    fn tab(&self, id: TabId) -> Option<&Tab>;
    fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab>;
    /// A tab's number, as its header shows it.
    fn tab_number(&self, tab: TabId) -> usize;
    /// A tab's label with its directory's name in place of a PR's title.
    fn tab_label_without_pr_title(&self, tab: TabId) -> String;
    /// What the tabs' directories' lookups last said (src/facts).
    fn facts(&self) -> &crate::facts::Facts;

    /// Says something in a box, to a client or the latest one.
    fn say(&mut self, client: Option<ClientId>, text: &str);

    /// Whether a pane's screen shows a prompt Claude draws.
    fn prompt_shown(&self, pane: PaneId) -> bool;
    /// Types into a pane's Claude, what its prompt holds kept.
    fn type_into_claude(&mut self, pane: PaneId, presses: Vec<crate::agent::screen::Press>);
    /// A pane's record for `switchboard list`, or null.
    fn agent_json(&self, pane: PaneId) -> serde_json::Value;

    /// Whether the sidebar has a session's keys (src/sidebar).
    fn sidebar_focused(&self, session: &str) -> bool;
    /// Gives the keys back from the sidebar.
    fn sidebar_leave(&mut self, session: &str);
    /// What the sidebar last read of a pane's Claude.
    fn sidebar_row(&self, pane: PaneId) -> Option<&crate::sidebar::PaneRead>;
    /// Every tab as the sidebar models it, in its groups and order.
    fn sidebar_all_tabs(&self) -> Vec<crate::sidebar::TabModel>;

    fn panes(&self) -> &HashMap<PaneId, PaneSlot>;
    fn sessions(&self) -> &[Session];
    /// Whether a tab's plan note is being looked for, off the task
    /// (src/tabs/beside.rs).
    fn plan_looked_for(&mut self, tab: TabId, looking: bool);
    /// Autopilot's state (src/autopilot).
    fn autopilot(&self) -> &crate::autopilot::Autopilot;
    /// Autopilot's mode: as it holds it, else, while autopilot runs (a tab
    /// it closes reaching Notes), as it last wrote it.
    fn autopilot_mode(&self) -> crate::autopilot::Mode;
    fn tabs(&self) -> &HashMap<TabId, Tab>;
    /// Mission control's lists of worktrees read again, after some were
    /// removed (src/mission).
    fn mission_worktrees_removed(&mut self);
    /// A tab's close question, read off the task, opened
    /// (src/ui/close_offer.rs).
    fn ask_close_offered(
        &mut self,
        client: ClientId,
        tab: TabId,
        asked: crate::ui::close_offer::Asked,
    );
    /// The client used last.
    fn latest_client(&self) -> Option<ClientId>;
    /// Asks for a directory, the client's pane's first (src/work/serve.rs).
    fn pick_dir_boxed(&mut self, client: ClientId, title: &str, then: Then1<PathBuf>);
    /// Marks the next box a client opens as about `tab` (`about_tab`).
    fn about_next(&mut self, client: ClientId, tab: TabId);
    /// Opens a box over a client's screen, `then` run with what it ended
    /// with.
    fn open(&mut self, client: ClientId, overlay: Box<dyn Overlay>, then: Option<Then>);
    /// Runs another program in a pane in place of its own.
    fn replace_program(&mut self, pane: PaneId, command: Option<Vec<String>>)
    -> anyhow::Result<()>;
    /// The directory a pane is in, as its tab follows it.
    fn pane_dir(&self, pane: PaneId) -> Option<PathBuf>;
    /// The directory the view keys read for a tab with `pane` focused, read
    /// from the processes and the disk only as it is resolved.
    fn view_dir(&self, tab: TabId, pane: PaneId) -> crate::mux::pane_dir::ViewDir;
    /// The directories of a tab's panes, its Claude's first (`Server::tab_dirs`).
    fn tab_dirs(&self, tab: TabId) -> Vec<PathBuf>;

    /// A tab's Claude pane.
    fn tab_claude_pane(&self, tab: TabId) -> Option<PaneId>;
    /// A tab's directory, as its name follows it.
    fn tab_path(&self, tab: TabId) -> Option<&std::path::Path>;
    /// A tab's branch, as its name shows it.
    fn tab_branch(&self, tab: TabId) -> Option<String>;
    /// A tab's current PR (src/tabs/prs.rs).
    fn tab_current_pr(&self, tab: TabId) -> Option<crate::tabs::prs::TabPr>;
    /// A tab's current PR when it isn't its branch's.
    fn tab_current_pr_elsewhere(&self, tab: TabId) -> Option<crate::tabs::prs::TabPr>;
    /// What the lookups last said of a PR.
    fn tab_pr_facts(&self, pr: &crate::tabs::prs::TabPr) -> Option<&crate::facts::PrFacts>;
    /// A PR's description as the lookups hold it.
    fn pr_body_held(&self, url: &str) -> Option<String>;
    /// A tab's ticket, for its directory.
    fn tab_ticket_at(&self, tab: TabId, dir: &std::path::Path) -> Option<crate::tickets::Ticket>;
    /// A tab's ticket's ID, when known, its service on or off.
    fn ticket_short_any(&self, tab: TabId) -> Option<String>;
    /// A ticket as the Tickets view holds it.
    fn ticket_held(&self, id: &str) -> Option<&serde_json::Value>;
    /// A tab's note, as M-e finds it.
    fn note_for(&self, tab: TabId) -> Option<String>;

    /// The remote front-ends' reading of a Claude pane (src/remote).
    fn remote_claude_pane(&self, pane: PaneId) -> Result<(), String>;
    fn remote_prompt_of(&self, pane: PaneId) -> Option<crate::agent::screen::Prompt>;
    fn remote_asking(&self, pane: PaneId) -> bool;
    /// The dialog a Claude pane shows before its session starts, while no
    /// session is known for it.
    fn remote_dialog(&self, pane: PaneId) -> Option<crate::agent::screen::Dialog>;
    fn remote_stoppable(&self, pane: PaneId) -> Result<(), String>;
    /// Whether a Claude pane shows something asked the phone can't read.
    fn remote_unread(&self, pane: PaneId) -> bool;

    /// An option run with no client, finished on the server and answered.
    fn option_finished(&mut self, done: crate::remote::options::Finished);
    fn frontends_event(&mut self, event: crate::mux::frontends::FrontendsEvent);
    fn frontend_job_over(&mut self, job: switchboard_protocol::JobId, came: Result<String, String>);

    /// Shows a tip once (src/ui/tip.rs); whether it showed.
    fn tip(&mut self, name: &str, client: Option<ClientId>) -> bool;
    /// How many routines' runs are under way (src/routines).
    fn routines_running(&self) -> usize;
    /// Autopilot's tabs open and not landed, while it is on and not paused.
    fn autopilot_open_tabs(&self) -> usize;

    /// Whether you're away, for pausing the lookups that only matter while
    /// you're here (GitHub, Linear, the calendar feed; `pause_when_away`
    fn away(&self) -> bool;
    /// The directory `pane_dir` names, which may no longer exist (a
    /// worktree removed under the pane) before it climbs to the nearest
    fn pane_dir_as_said(&self, pane: PaneId) -> Option<PathBuf>;
    /// The directory a pane is in as its Claude or its program has it:
    /// where its Claude last said it works, while that Claude is still in
    fn pane_own_dir_as_said(&self, pane: PaneId) -> Option<PathBuf>;

    /// Something that may change what mission control shows has happened:
    /// every snapshot taken before it is put together again.
    fn mission_changed(&mut self);

    /// The slots changed: the Resources view, once it has data, shows it
    /// at once rather than at its next reading.
    fn usage_slots_changed(&mut self);

    /// Closes every overlay of a kind on a client, each opener told it was
    /// dismissed.
    fn close_overlays(&mut self, client: ClientId, kind: &str);
    /// The parked pane `parked` brought beside the tool standing in for it,
    /// whichever pane has the focus. False when no tool stands in for it.
    fn unpark_beside(&mut self, parked: PaneId) -> bool;
    /// Focuses a pane, its tab made current in its session, the focus taken
    /// out of the session's sidebar.
    fn focus_pane(&mut self, pane: PaneId);
    fn leave_copy(&mut self, pane: PaneId);
    /// Goes to a tab: mission control closes, the tab comes to the front and
    /// its pane takes the focus, in its own session, listed in its sidebar.
    fn mission_go(&mut self, client: ClientId, tab: TabId);
    /// A tab's panes, a Claude parked behind the diff or lazygit included:
    /// the tab still shows what it is doing, and looking at the tab sees it
    fn tab_panes(&self, tab: TabId) -> Vec<PaneId>;

    /// A new tab in a session, after its current one, made current when
    /// `opened` is `Opened::Front`; gives the tab and its pane.
    fn new_tab(
        &mut self,
        session: &str,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        name: Option<String>,
        opened: Opened,
    ) -> anyhow::Result<(TabId, PaneId)>;

    /// Whether the Calendar view needs a tab to keep it, as the starter
    /// Calendar routine is made (`starters::Was`): no feed (known to be
    fn calendar_needs_tab(&mut self) -> bool;
    /// The current pane of a client's session.
    fn current_pane(&self, id: ClientId) -> Option<PaneId>;
    /// The view a client that draws mission control itself has in front
    /// (src/mux/native/own_views.rs).
    fn own_view_in_front(&self, client: ClientId) -> Option<&str>;
    /// That view as it is shown there, but for the tabs, and the chosen
    /// row's place.
    fn own_view_shown(
        &mut self,
        client: ClientId,
    ) -> Option<(crate::mission::views::View, Option<usize>)>;
    /// What the last action did, in mission control's footer when it is
    /// open, else in a box.
    fn mission_note(&mut self, client: ClientId, note: String);
    /// Whether a pane runs Claude, by its program's name or a session file
    /// in front (tmux/claude-pane.sh, `sessions::pane_runs_claude`).
    fn runs_claude(&self, pane: PaneId) -> bool;
    /// Sets a source's notifications (an empty list takes them away) and
    /// draws every client again when they changed.
    fn set_notices(&mut self, source: &str, items: Vec<crate::items::Item>);
    fn set_tab_opt(&mut self, tab: TabId, name: &str, value: Option<&str>);
    /// The tab's own name: its `@tab_name` option (what M-p's "Rename the
    /// tab", `/shape` and `/wt` for a note's item set, and `/wt` for a ticket clears), first, as
    fn tab_own_name(&self, tab: TabId) -> Option<&str>;

    /// The colors a pane's program is told the terminal draws in: the
    /// terminal's own, with the text and background `terminal_colors`
    fn pane_colors(&self) -> crate::mux::terminal::Colors;
    /// Sends graphics commands from a pane in `tab` to every client showing
    /// its session that takes them (all but those the server draws the
    fn pass_graphics(&mut self, tab: TabId, commands: Vec<Vec<u8>>);
    /// A cell's size in the pixels pictures are drawn in: the terminal's
    /// answer when asked, else what its window's pixels make, else the
    fn picture_cell(&self) -> (u16, u16);

    fn dirty_tab(&mut self, tab: TabId);
    /// Whether a tab is a session's Notifications window.
    fn is_notices_tab(&self, tab: TabId) -> bool;
    /// Works out what a tab shows from the directory of the pane it is named
    /// after, starting any lookup that directory needs, and redraws the
    fn name_tab(&mut self, tab_id: TabId);
    /// Every pane of a tab, the ones parked behind its tools included.
    fn panes_with_parked(&self, tab: TabId) -> Vec<PaneId>;
    /// A new pane on a side of `target`, in `cwd` (the target's directory
    /// when `None`); focused unless `background`.
    fn split(
        &mut self,
        target: PaneId,
        side: Direction,
        cwd: Option<PathBuf>,
        command: Option<Vec<String>>,
        percent: Option<u16>,
        background: bool,
    ) -> anyhow::Result<PaneId>;
    /// A tab's state, as its mark shows it.
    fn tab_agent(&self, tab: TabId) -> Option<State>;
    /// The tab's label (what tmux kept in `@tab_label`): its own name, else
    /// its ticket and title, else its directory's name, with `#<PR> ` in
    fn tab_label(&self, tab: TabId) -> String;

    /// A notification put out of the sidebar by you: dismissed, or read.
    /// With `late`, read over dismissed too (`History::mark`).
    fn notice_history_mark(
        &mut self,
        source: &str,
        id: &str,
        how: crate::sidebar::history::Sidebar,
        late: bool,
    );
    /// A source's notifications put away by you, as dismissed: the one
    /// with this id, or every one it shows.
    fn notices_dismissed(&mut self, source: &str, id: Option<&str>);
    /// A note shown in Notes, and Notes gone to, as notes-open.sh's `note`
    /// did for a new note's notification: opened in the running app through
    fn open_note(&mut self, client: ClientId, rel: &str);

    /// Before M-v opens beside a narrow lone pane: what is beside the pane
    /// now (a tool standing in beside it, Notes, a view, a link read, a CI
    fn clear_beside(&mut self, tab_id: TabId) -> Option<(PaneId, u16)>;
    /// Whether a tool `open_in_place` opens goes in the empty side panel
    /// beside the tab's narrow lone pane rather than in the pane's place.
    fn side_panel_spare(&self, tab_id: TabId) -> bool;
    /// What `clear_beside` would keep and close, changing nothing.
    fn beside(&self, tab_id: TabId) -> Option<crate::diff::in_place::Beside>;
    /// What every view key does beside a narrow lone pane: what is beside
    /// it closed, and `command` run there as tool `tool` at the width the
    /// pane keeps; None, changing nothing, with nothing beside it.
    fn take_side_panel(
        &mut self,
        tab_id: TabId,
        tool: &str,
        command: Vec<String>,
        client: Option<ClientId>,
    ) -> Option<anyhow::Result<PaneId>>;
    /// `pane`, left of what is beside it, made `keep` columns wide.
    fn keep_width(&mut self, pane: PaneId, keep: u16);
    /// Whether a pane is a view, by its mark and the program it runs now.
    fn runs_view(&self, pane: PaneId) -> bool;
    /// Whether a pane still runs the tool its `@in_place` names.
    fn runs_tool(&self, pane: PaneId) -> bool;
    /// Ends a pane M-w closed and takes it out, leaving its tab: the tab's
    /// last pane (beside Notes, or left last while M-w's question waited)
    fn close_only_pane(&mut self, pane: PaneId, keep_tab: bool);
    /// Shows a client a tab, in whichever session it is.
    fn go_to_tab(&mut self, client: ClientId, tab: TabId);
    /// The pane drawn where a parked pane was: the tool standing in for
    /// it, or, when that tool is parked behind another, the one in front.
    fn in_front_of(&self, parked: PaneId) -> Option<PaneId>;
    /// Ends a pane's program and takes it out (its tab too, when it was the last).
    fn kill_pane(&mut self, pane: PaneId);
    /// What a client's message says while it is up, in its box.
    fn message_shown(&self, client: ClientId) -> Option<String>;
    /// M-p's "Open a file from this pane in the side panel": the files the
    /// pane names, newest first, then the repository's, found by typing.
    fn open_code(&mut self, client: ClientId);
    /// Runs `command` in `pane`'s place, as tool `tool`; gives the tool's
    /// pane. The pane waits, parked, until the tool's pane goes.
    fn open_in_place(
        &mut self,
        pane: PaneId,
        tool: &str,
        command: Vec<String>,
        client: Option<ClientId>,
    ) -> anyhow::Result<PaneId>;
    /// Whether a pane is parked, out of every layout.
    fn parked(&self, pane: PaneId) -> bool;
    /// The pane a tool's pane stands in for, while it is still there.
    fn parked_of(&self, tool: PaneId) -> Option<PaneId>;
    /// `say`, up for this many seconds.
    fn say_for(&mut self, client: Option<ClientId>, text: &str, seconds: u64);
    /// `say_for` in a box of a kind of its own, which other messages leave up.
    fn say_as(&mut self, client: Option<ClientId>, text: &str, seconds: u64, kind: &'static str);
    /// The note the app in `pane` shows: its `@notes_note`, which an app
    /// started with an app in each tab keeps, else, for the one Notes,
    fn shown_in(&self, pane: PaneId) -> Option<String>;
    /// The open tab numbered `n`, in any session.
    fn tab_numbered(&self, n: usize) -> Option<TabId>;
    /// Every PR the tab follows, in the order opened (`tabs::prs::joined`):
    /// its branch's alone with Settings' `github` off.
    fn tab_prs(&self, tab: TabId) -> Vec<TabPr>;
    /// Puts text on the clipboard: through the clients' terminals (OSC 52),
    /// which reaches the computer you're at even over SSH, and the desktop's
    fn to_clipboard(&mut self, client: Option<ClientId>, text: &str);
    /// The tool's pane for `pane`: itself when it is one, else the one in
    /// its tab standing in for it (beside it).
    fn tool_for(&self, pane: PaneId) -> Option<PaneId>;
    /// Closes a client's message.
    fn unsay(&mut self, client: ClientId);
    /// Tells each open PR and ticket view what the lookups know of its PR
    /// (the tab's facts) or its ticket (the Tickets lookup's copy: its
    fn views_follow(&mut self, answered: Option<&str>);

    /// The tab, and its pane in copy mode on the last line showing `text`,
    /// the match selected; with the pane gone or the text no longer there,
    fn mission_go_to_match(
        &mut self,
        client: crate::mux::server::ClientId,
        tab: crate::mux::TabId,
        pane: crate::mux::PaneId,
        text: &str,
    );
    /// The panes a search of what the tabs show reads (M-j's picker, M-F's
    /// Tabs): every open tab's, but one parked behind a tool in its place
    fn searchable_panes(&self) -> Vec<(crate::mux::PaneId, &crate::mux::server::PaneSlot)>;

    /// Opens beside a new tab's pane the first view it has, in place of one
    /// opened before that comes after it; leaves the tab alone for good
    fn beside_check(&mut self, tab: crate::mux::TabId);
    /// The tab's note shown, if Notes is beside it (a note just chosen for
    /// it).
    fn notes_show(&mut self, tab: crate::mux::TabId);
    /// The palette, with what the app in front answered (`front`).
    fn open_palette_with(
        &mut self,
        client: crate::mux::server::ClientId,
        front: Option<crate::ui::palette::Answered>,
    );
    /// The app in front of a native client answered for its menu bar.
    fn native_answered(
        &mut self,
        client: crate::mux::server::ClientId,
        asked_for: crate::mux::native::InFront,
        answered: Option<crate::ui::palette::Answered>,
    );

    /// A tab left as you set it: nothing more opens beside its pane.
    fn beside_done(&mut self, tab: crate::mux::TabId);
    /// `break_pane`, the new tab made current only with `select` (tmux's
    /// `break-pane -d` without it).
    fn break_pane_to(
        &mut self,
        pane: crate::mux::PaneId,
        select: bool,
    ) -> anyhow::Result<crate::mux::TabId>;
    /// The directory a pane is in, for a picker that offers it first.
    fn dir_of(&self, pane: crate::mux::PaneId) -> Option<std::path::PathBuf>;
    /// Draws again every client of a tab's session, whichever tab it shows:
    /// the sidebar lists them all.
    fn dirty_everywhere(&mut self, tab: crate::mux::TabId);
    /// Shows a client a pane, in whichever session it is.
    fn go_to_pane(&mut self, client: crate::mux::server::ClientId, pane: crate::mux::PaneId);
    /// The panes in a tab's layout.
    fn pane_count(&self, tab: crate::mux::TabId) -> usize;
    fn pane_marked(&self, pane: crate::mux::PaneId, name: &str) -> bool;
    fn pane_tab(&self, pane: crate::mux::PaneId) -> Option<crate::mux::TabId>;
    /// Lays a tab's panes out for its session's size, resizing each pane.
    fn relayout(&mut self, tab_id: crate::mux::TabId);
    fn set_pane_opt(&mut self, pane: crate::mux::PaneId, name: &str, value: Option<&str>);
    fn tab_opt(&self, tab: crate::mux::TabId, name: &str) -> Option<String>;
    /// Moves a tab to the end of its session's tabs, so tabs opened one
    /// after another keep the order they were asked for in and no open tab
    fn tab_to_end(&mut self, tab: crate::mux::TabId);
    /// Takes a pane out of its tab without ending its program, for putting
    /// it in another (tmux's `join-pane` took a pane from its window so):
    fn take_out(&mut self, pane: crate::mux::PaneId) -> Option<crate::mux::TabId>;

    /// Where a PR's branch is checked out, for M-d on a tab's current PR
    /// from another branch: an open tab's directory, else a worktree mission
    fn checkout_of_pr(&self, pr: &crate::tabs::prs::TabPr) -> Result<std::path::PathBuf, String>;
    /// `tab_current_pr_elsewhere` when you picked it, which M-d opens where
    /// its branch is checked out; a PR current only by being newest leaves
    fn tab_picked_pr_elsewhere(&self, tab: crate::mux::TabId) -> Option<crate::tabs::prs::TabPr>;
    /// M-p's "side" (`beside`) and "full": the pane the tool stands in for
    /// beside it on its left, half the width, or parked again.
    fn tool_beside(&mut self, client: crate::mux::server::ClientId, beside: bool);

    fn act(&mut self, id: crate::mux::server::ClientId, action: crate::mux::keys::Action);
    /// Opens a native client's own view of the tab's PR, or of `ticket`, in
    /// place of a pane; false where the client draws none, or none of this.
    fn open_app_view(
        &mut self,
        client: ClientId,
        tab: TabId,
        pane: PaneId,
        ticket: Option<String>,
    ) -> bool;
    /// Closes it, when it is the one named; whether there was one.
    fn close_app_view(&mut self, client: ClientId, tab: TabId, named: Option<&str>) -> bool;
    /// Closes the one that hides this pane; whether one did.
    fn uncover(&mut self, client: ClientId, pane: PaneId) -> bool;
    /// Has each client's own view of a tab's ticket show `ticket`, or close
    /// with none; the clients that had one.
    fn app_views_on_ticket(&mut self, tab: TabId, ticket: Option<&str>) -> Vec<ClientId>;
    /// The one in front of a client, by the name its commands start with, and
    /// whether it has the keys.
    fn app_view_shown(&self, client: ClientId) -> Option<(&super::native::wire::Viewed, bool)>;
    /// Tells the clients' own views of a read that has answered.
    fn app_views_read(&mut self, file: &std::path::Path);
    /// Has the one in front do something of its own menu's.
    fn app_view_runs(&mut self, client: ClientId, offer: &str);
    /// Brings the first of the tabs just opened to the front.
    fn front(&mut self, client: crate::mux::server::ClientId, tabs: &[crate::mux::TabId]);
    fn mission_redraw(&mut self);
    /// Opens mission control on a client (or brings the one open there to
    /// the view asked for).
    fn open_mission(
        &mut self,
        client: crate::mux::server::ClientId,
        how: crate::mission::serve::Opening,
    );
    /// Opens a tab for `work` at the end of the client's session, in `dir`,
    /// in front or behind as `opened` says; says why when it can't.
    fn open_work_tab(
        &mut self,
        client: crate::mux::server::ClientId,
        dir: &std::path::Path,
        work: crate::work::tab::Work,
        opened: crate::mux::server::Opened,
    ) -> Option<crate::mux::TabId>;
    /// A tab's own widest width for its lone pane (`@lone_width`):
    /// `Some(None)` to fill the width, none when it takes Settings'
    fn own_width(&self, tab: crate::mux::TabId) -> Option<Option<u16>>;
    /// Presses keys and text in a pane, a paste given a moment to land
    /// before what follows it.
    fn press(&mut self, pane: crate::mux::PaneId, presses: Vec<crate::agent::screen::Press>);
    /// The prompt a tab's Claude shows, read off its screen.
    fn prompt_of(&self, tab: crate::mux::TabId) -> Option<crate::agent::screen::Prompt>;
    /// A tab's name typed in; empty names it after its directory again.
    fn rename_tab(&mut self, client: crate::mux::server::ClientId, tab: crate::mux::TabId);
    fn select_tab(&mut self, session: &str, tab: crate::mux::TabId);
    /// Gives a tab a widest width of its own for its lone pane (`Some(None)`
    /// filling the width), or none to take Settings' `lone_pane_width`
    fn set_own_width(&mut self, tab: crate::mux::TabId, cap: Option<Option<u16>>);
    /// M-p's "Filter the sidebar to a repository": a picker of the
    /// repositories the session's tabs are in, each with how many tabs,
    fn sidebar_pick_repo(&mut self, client: crate::mux::server::ClientId);
    /// M-p's "Select several tabs in the sidebar": the focus into the
    /// sidebar, select mode on with the tab in front selected when the
    fn sidebar_select_start(&mut self, client: crate::mux::server::ClientId);
    /// Filters a session's sidebar to one repository (a main clone's
    /// directory), every other one's tabs folded under Other repos, or
    fn sidebar_set_repo(&mut self, session: &str, repo: Option<std::path::PathBuf>);
    /// Gives a session's sidebar a width of its own (held between
    /// `config::LEAST` and half the window), or with none sidebar.json's
    fn sidebar_set_width(&mut self, session: &str, width: Option<i32>) -> bool;
    /// The cursor onto the first notification, in the sidebar of the
    /// client's session, the Notifications window coming to the front on it
    fn sidebar_to_notices(&mut self, client: crate::mux::server::ClientId);
    /// The whole trail of places a session visited, as board 58 draws it:
    /// the forward ones furthest first, the place you are on marked "you
    fn sidebar_trail_menu(&mut self, client: crate::mux::server::ClientId, session: &str);
    /// Mission control's views by group, as board 60 draws them: each
    /// view that is on under Work, Code, Day and System, the Tabs view
    fn sidebar_views_menu(&mut self, client: crate::mux::server::ClientId);
    /// Shows a client another session, as tmux's `switch-client`.
    fn switch_client(&mut self, id: crate::mux::server::ClientId, session: &str);
    /// Opens a tab at the end of the client's session, in `dir`, running
    /// `command`, in front or behind as `opened` says. Says why when it can't.
    fn tab_at_end(
        &mut self,
        client: crate::mux::server::ClientId,
        dir: &std::path::Path,
        command: Vec<String>,
        opened: crate::mux::server::Opened,
    ) -> Option<crate::mux::TabId>;
    /// Whether a tip has been shown.
    fn tip_was_seen(&mut self, name: &str) -> bool;

    /// Ends every pane of a tab and takes it out.
    fn kill_tab(&mut self, tab: crate::mux::TabId);
    /// The tab pinned or unpinned, as M-f does, whichever it was.
    fn set_pin(&mut self, tab: crate::mux::TabId, pin: bool);
    /// A tab's reminder set (its time, in seconds, and what for, empty for
    /// nothing) or, with `None`, cleared: its `@remind_at` and
    fn write_reminder(&mut self, tab: crate::mux::TabId, reminder: Option<(i64, &str)>);

    /// Names every tab again, and forgets what was kept for tabs and
    /// directories that are gone.
    fn name_all_tabs(&mut self);
    /// The tab's current PR's number (`tabs::prs::current`): the one
    /// picked, else its branch's, else the newest the server's rule takes.
    fn tab_pr(&self, tab: crate::mux::TabId) -> Option<u64>;
    /// The repository the tab's PR is in, when its lookup said: origin's,
    /// or in a fork's clone the project upstream names.
    fn tab_pr_repo(&self, tab: crate::mux::TabId) -> Option<crate::integrations::github::Repo>;

    /// Counts the listed PRs each tab is on the head branch of as worked
    /// on, then takes the merged and closed PRs (`done`) a tab's session
    /// opened off its list once they have been seen so, but those the
    /// lookups keep (`Server::drop_finished_tab_prs`).
    fn drop_finished_tab_prs(&mut self, done: &dyn Fn(&crate::tabs::prs::TabPr) -> bool);

    fn ask_items(
        &mut self,
        client: crate::mux::server::ClientId,
        repo: std::path::PathBuf,
        notes: std::path::PathBuf,
        note: String,
    );
    /// The palette's "Start work on a PR": its number or URL, the
    /// clipboard's when it holds one. A URL names its own repository, which
    fn ask_pr(&mut self, client: crate::mux::server::ClientId, found: crate::work::serve::Found);
    /// The palette's "Continue shaping Linear tickets": which tickets, the
    /// clipboard's when it holds only tickets, then which directory to shape
    fn ask_shaping(
        &mut self,
        client: crate::mux::server::ClientId,
        found: crate::work::serve::Found,
    );
    /// Which items to shape: the first row shapes those selected, any other
    /// selects or deselects its item and asks again, what was typed kept.
    fn ask_which_items(
        &mut self,
        client: crate::mux::server::ClientId,
        title: String,
        items: Vec<crate::work::shape_note::Item>,
        selected: Vec<bool>,
        query: String,
    );
    /// The box opened again on `fields` as they were typed, after another
    /// question (a note picked, a confirm said no), with `problem` under
    fn autopilot_box_again(
        &mut self,
        client: crate::mux::server::ClientId,
        fields: crate::autopilot::settings_box::Fields,
        was: crate::autopilot::settings_box::Fields,
        problem: String,
        focus: crate::autopilot::settings_box::Part,
    );
    fn autopilot_box_open(
        &mut self,
        client: crate::mux::server::ClientId,
        fields: crate::autopilot::settings_box::Fields,
        was: crate::autopilot::settings_box::Fields,
        context: crate::autopilot::settings_box::Context,
        focus: crate::autopilot::settings_box::Part,
    );
    /// The fields checked and written into the mode at once: the
    /// repository's main clone and how it lands looked at off the task
    fn autopilot_box_write(
        &mut self,
        client: crate::mux::server::ClientId,
        fields: crate::autopilot::settings_box::Fields,
        was: crate::autopilot::settings_box::Fields,
    );
    /// Whether autopilot is on and works `note` (its path in the notes
    /// directory), for the "Work on this item" box's row putting an item
    fn autopilot_works(&self, note: &str) -> bool;
    /// The fields, checked by `FieldsCheck::run`, written into the mode,
    /// which starts it while it is off: what to say of it, or why it
    fn autopilot_write_checked(
        &mut self,
        fields: &crate::autopilot::settings_box::Fields,
        was: &crate::autopilot::settings_box::Fields,
        checked: crate::autopilot::serve::Checked,
    ) -> Result<String, String>;
    /// A tab running `wt` on each ticket, in the repository `repo`.
    fn open_ticket_tabs(
        &mut self,
        client: crate::mux::server::ClientId,
        repo: &std::path::Path,
        tickets: &[String],
    );
    /// The review tab of PR `number`, once it is picked: the PR checked out
    /// untrusted first, off the server's task, then a tab running Claude
    fn review_tab(
        &mut self,
        client: crate::mux::server::ClientId,
        repo: std::path::PathBuf,
        number: u64,
        title: Option<String>,
    );
    /// Says PR `number` is a draft, which "Review a contributor's PR"
    /// doesn't take.
    fn say_draft(&mut self, client: crate::mux::server::ClientId, number: u64);
    /// The note's items read, then asked which to shape.
    fn shape_items_of(
        &mut self,
        client: crate::mux::server::ClientId,
        notes: std::path::PathBuf,
        note: String,
    );
    /// The "Work on this item" box (src/work/item_box.rs) for
    /// `open`'s item, on the repository `chosen` (by its place among the
    fn work_item_box(
        &mut self,
        client: crate::mux::server::ClientId,
        open: crate::work::serve::ItemOpen,
        chosen: Option<usize>,
    );
    /// M-W: with Linear tickets on the clipboard, those first (to change
    /// before taking them), then the repository, those whose `tickets` is
    fn work_on_tickets(
        &mut self,
        client: crate::mux::server::ClientId,
        found: crate::work::serve::Found,
    );

    /// The menu `m`, Enter on its line or heading, or its heading's button
    /// in mission control opens, moved through
    fn autopilot_menu(&mut self, client: crate::mux::server::ClientId);
    /// `autopilot-next <note> <line>`: the unticked item on that line of
    /// the note autopilot works put next in its queue, before the rest of
    fn autopilot_put_next(
        &mut self,
        client: crate::mux::server::ClientId,
        note: String,
        line: usize,
        expected: Option<String>,
    );
    /// The mode, on and working another note, switched to `note` (M-p's
    /// "Autopilot: work “<note>”" in Notes, said yes to): saved as its
    fn autopilot_switch_note(&mut self, client: crate::mux::server::ClientId, note: String);
    fn dirty_session(&mut self, name: &str);
    /// Keeps a session's Notifications window last among its tabs, so it
    /// never takes a number from a tab opened after it.
    fn notices_last(&mut self, session: &str);
    fn session_mut(&mut self, name: &str) -> Option<&mut crate::mux::server::Session>;
    /// The session a tab belongs to.
    fn session_of_tab(&self, tab: crate::mux::TabId) -> Option<&crate::mux::server::Session>;

    /// Notes' M-p, the repository picked (`Autopilot::work_note`): mission
    /// control's tabs, then the mode's settings box for `note`.
    fn autopilot_work_note(
        &mut self,
        client: crate::mux::server::ClientId,
        repo: &std::path::Path,
        note: String,
    );

    /// Whether you're away, whatever `pause_when_away` says, for what the
    /// daemon paused on its own reading of presence (working a note
    fn away_now(&self) -> bool;
    /// A tab opening a worktree's work (`worktree::opens_work`) marked to
    /// land without asking (`LAND`) as Settings' `land_without_asking`
    fn land_as_set(&mut self, tab: crate::mux::TabId);
    /// What a notification led to, in a few words ("you went to tab 5"):
    /// the occurrence that came at `occurrence` when given, else its
    fn led_to(&mut self, source: &str, id: &str, occurrence: Option<i64>, words: &str);
    /// What `mission_run` gave, said in mission control: at once, under
    /// its busy box, or once its work off the task is done.
    fn mission_ran(
        &mut self,
        client: crate::mux::server::ClientId,
        label: &str,
        ran: crate::mission::serve::Ran,
    );
    /// A source's notifications kept in the history as dismissed without the
    /// sidebar ever showing them (what a setting keeps quiet), and none of
    fn notices_put_away(&mut self, source: &str, items: Vec<crate::items::Item>);
    /// Whether a tab is the one in front in a session someone is looking at
    /// (tmux's `window_active` and `session_attached`).
    fn tab_in_front(&self, tab: crate::mux::TabId) -> bool;

    /// Mission control's Landing view, with the view_landing setting on:
    /// there only while something lands in a repository a tab is in, while
    fn landing_view(&mut self, keep: bool) -> Option<crate::items::ViewData>;

    /// Runs one command; `pane` is the caller's `SWITCHBOARD_PANE`, and
    /// `by_hand` whether it was run as `switchboard <command>` from a
    fn command(
        &mut self,
        args: &[String],
        cwd: &std::path::Path,
        pane: Option<&str>,
        stdin: Option<&[u8]>,
        by_hand: bool,
    ) -> crate::mux::server::Reply;
    /// The next box opened takes the place of the one Esc would go back to
    /// (a box come back with what was typed in it and why), so Esc in it
    fn in_place_of_last(&mut self, client: crate::mux::server::ClientId);
    /// Closes mission control on a client, and whatever is open over it.
    fn mission_close(&mut self, client: crate::mux::server::ClientId);
    /// Whether mission control is open in the window that has a client's keys.
    fn mission_in_front(&self, client: crate::mux::server::ClientId) -> bool;
    /// How the next box opened on a client opens again, for one opened from
    /// it to go back to it: M-p's palette, and the command picked in it.
    fn reopens_with(&mut self, client: crate::mux::server::ClientId, reopen: crate::ui::Reopen);

    /// M-p: every command, to type in and pick from; the pick runs as its
    /// key would, then is remembered, and its key's tip comes a moment later.
    fn open_palette(&mut self, client: crate::mux::server::ClientId);
}

/// What a part asks of the server that takes a closure: built on `Ctx`'s
/// own methods, for any `Ctx`.
pub trait CtxExt: Ctx {
    /// Asks a yes or no question; `then` is told the answer.
    fn ask(
        &mut self,
        client: ClientId,
        question: crate::ui::Confirm,
        then: impl FnOnce(&mut dyn Ctx, ClientId, bool) + Send + 'static,
    ) {
        let then: Then = Box::new(move |ctx, c, o| then(ctx, c, o == Outcome::Yes));
        self.open(client, Box::new(question), Some(then));
    }

    /// Shows a menu; `then` is told the option chosen, by its place, or
    /// `None` when it was closed without one.
    fn choose(
        &mut self,
        client: ClientId,
        menu: crate::ui::Menu,
        then: impl FnOnce(&mut dyn Ctx, ClientId, Option<usize>) + Send + 'static,
    ) {
        let then: Then = Box::new(move |ctx, c, o| {
            let chose = match o {
                Outcome::Chose(i) => Some(i),
                _ => None,
            };
            then(ctx, c, chose)
        });
        self.open(client, Box::new(menu), Some(then));
    }

    /// Shows a list to pick from; `then` is told the item picked, or `None`.
    fn pick(
        &mut self,
        client: ClientId,
        picker: crate::ui::Picker,
        then: impl FnOnce(&mut dyn Ctx, ClientId, Option<crate::ui::Picked>) + Send + 'static,
    ) {
        let then: Then = Box::new(move |ctx, c, o| {
            let picked = match o {
                Outcome::Picked(p) => Some(p),
                _ => None,
            };
            then(ctx, c, picked)
        });
        self.open(client, Box::new(picker), Some(then));
    }

    /// As `pick`, for a list whose rows can be marked and taken together.
    fn pick_many(
        &mut self,
        client: ClientId,
        picker: crate::ui::Picker,
        then: impl FnOnce(&mut dyn Ctx, ClientId, Vec<crate::ui::Picked>) + Send + 'static,
    ) {
        let then: Then = Box::new(move |ctx, c, o| {
            let picked = match o {
                Outcome::Picked(p) => vec![p],
                Outcome::PickedMany(many) => many,
                _ => Vec::new(),
            };
            then(ctx, c, picked)
        });
        self.open(client, Box::new(picker), Some(then));
    }

    /// As `pick`, for a list that does a second thing with a row: `then`
    /// is told the item, and whether it was taken with Ctrl-O for that.
    fn pick_also(
        &mut self,
        client: ClientId,
        picker: crate::ui::Picker,
        then: impl FnOnce(&mut dyn Ctx, ClientId, Option<(crate::ui::Picked, bool)>) + Send + 'static,
    ) {
        let then: Then = Box::new(move |ctx, c, o| {
            let picked = match o {
                Outcome::Picked(p) => Some((p, false)),
                Outcome::PickedAlso(p) => Some((p, true)),
                _ => None,
            };
            then(ctx, c, picked)
        });
        self.open(client, Box::new(picker), Some(then));
    }

    /// Does what comes after a wait in the window it was started from, while
    /// that one is still open, the keys staying in the one they are in by
    /// now.
    fn in_window(
        &mut self,
        client: ClientId,
        window: Option<Window>,
        then: impl FnOnce(&mut Self),
    ) {
        let away_from = self.clients_mut().get_mut(&client).and_then(|c| {
            let front = c.overlays.front();
            let elsewhere = window.filter(|w| c.overlays.mission_apart() && *w != front)?;
            c.overlays.bring(elsewhere);
            Some((front, c.overlays.answering.replace(elsewhere)))
        });
        then(self);
        if let Some((front, answering)) = away_from
            && let Some(c) = self.clients_mut().get_mut(&client)
        {
            c.overlays.answering = answering;
            if c.overlays.mission_apart() {
                c.overlays.bring(front);
            }
        }
    }

    /// The server's queue for a task that answers this client: each event is
    /// handled in the window the client asked in, as `in_window` does.
    fn answers(&self, client: impl Into<Option<ClientId>>) -> Answers {
        let asked = client.into().and_then(|id| {
            let c = self.clients().get(&id)?;
            Some((id, c.overlays.front()))
        });
        Answers {
            tx: self.queue(),
            asked,
        }
    }

    /// Runs `work` off the server's task and `then` with what it gives,
    /// back on it, while the client is still attached, in the window it was
    /// started from.
    fn off_task<T: Send + 'static>(
        &self,
        client: ClientId,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut dyn Ctx, ClientId, T) + Send + 'static,
    ) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        // The window is read once the command has run, which may open mission
        // control for what comes to stand over (autopilot's settings); one
        // that is itself an answer is in the window that is handled in.
        let answering = self.clients().get(&client);
        let answering = answering.and_then(|c| c.overlays.answering);
        self.soon(move |ctx| {
            let front = ctx.clients().get(&client).map(|c| c.overlays.front());
            let window = answering.or(front);
            let tx = ctx.queue();
            tokio::task::spawn_blocking(move || {
                let found = work();
                let _ = tx.send(Event::Run(Box::new(move |ctx| {
                    if ctx.clients().contains_key(&client) {
                        ctx.in_window(client, window, |ctx| then(ctx, client, found));
                    }
                })));
            });
        });
    }

    /// Runs `work` off the server's task and `then` with what it gives,
    /// back on it.
    fn in_background<T: Send + 'static>(
        &self,
        work: impl FnOnce() -> T + Send + 'static,
        then: impl FnOnce(&mut dyn Ctx, T) + Send + 'static,
    ) {
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let tx = self.queue();
        tokio::task::spawn_blocking(move || {
            let found = work();
            let _ = tx.send(Event::Run(Box::new(move |ctx| then(ctx, found))));
        });
    }

    /// Runs `then` back on the server's task once what it is doing now is
    /// done, after the events already waiting.
    fn soon(&self, then: impl FnOnce(&mut dyn Ctx) + Send + 'static) {
        let _ = self.queue().send(Event::Run(Box::new(then)));
    }

    /// Asks for a directory, the client's pane's first (src/work/serve.rs).
    fn pick_dir_for(
        &mut self,
        client: ClientId,
        title: &str,
        then: impl FnOnce(&mut dyn Ctx, ClientId, PathBuf) + Send + 'static,
    ) {
        self.pick_dir_boxed(client, title, Box::new(then));
    }
}

impl<C: Ctx + ?Sized> CtxExt for C {}

/// The server's queue for a client's answers (`CtxExt::answers`).
#[derive(Clone)]
pub struct Answers {
    tx: mpsc::UnboundedSender<Event>,
    asked: Option<(ClientId, Window)>,
}

impl Answers {
    pub fn send(&self, event: Event) {
        let _ = self.tx.send(match self.asked {
            Some((client, window)) => Event::Run(Box::new(move |ctx| {
                ctx.in_window(client, Some(window), |ctx| ctx.handle(event));
            })),
            None => event,
        });
    }

    /// The queue itself, for what no window is about.
    pub fn queue(&self) -> &mpsc::UnboundedSender<Event> {
        &self.tx
    }
}

/// Something run on the server's task, sent from off it (`Event::Run`).
pub type Run = Box<dyn FnOnce(&mut dyn Ctx) + Send>;

/// What a question for a client runs with its answer.
pub type Then1<T> = Box<dyn FnOnce(&mut dyn Ctx, ClientId, T) + Send>;

/// What a box opened through `Ctx::open` runs once it ends.
pub type Then = Box<dyn FnOnce(&mut dyn Ctx, ClientId, crate::ui::Outcome) + Send>;

impl dyn Ctx + '_ {
    /// Opens a box about a tab with `open`, marked so that it goes beside a
    /// narrow lone pane as a pane when the tab is the one in front of the
    /// client (UX 2.0 board 111).
    pub fn about_tab(&mut self, client: ClientId, tab: TabId, open: impl FnOnce(&mut dyn Ctx)) {
        self.about_next(client, tab);
        open(self);
        // A box `open` didn't open leaves nothing for the next one.
        if let Some(c) = self.client_mut(client) {
            c.overlays.about_next = None;
        }
    }

    /// Another part.
    pub fn part<P: Part>(&self) -> &P {
        self.parts().get::<P>()
    }

    pub fn part_mut<P: Part>(&mut self) -> &mut P {
        self.parts_mut().get_mut::<P>()
    }

    /// Runs another part's method with the server at hand.
    pub fn with<P: Part, R>(&mut self, f: impl FnOnce(&mut P, &mut dyn Ctx) -> R) -> R {
        let Some(mut part) = self.parts_mut().take(TypeId::of::<P>()) else {
            let mut fresh = P::stateless().unwrap_or_else(|| missing::<P>());
            return f(&mut fresh, self);
        };
        let r = {
            let any: &mut dyn Any = &mut *part;
            f(
                any.downcast_mut::<P>()
                    .expect("a part's slot holds its type"),
                self,
            )
        };
        self.parts_mut().put(part);
        self.run_pending(TypeId::of::<P>());
        r
    }

    /// Runs a part's method that answers nothing: at once, or, while the
    /// part runs (a server method it called reached it again), once it is
    /// back, so a part is told of what it set off itself, such as a tab it
    /// closed closing.
    pub fn notify<P: Part>(&mut self, f: impl FnOnce(&mut P, &mut dyn Ctx) + Send + 'static) {
        let id = TypeId::of::<P>();
        if self.parts().get_dyn(id).is_some() || !self.parts().has(id) {
            self.with(f);
        } else {
            self.parts_mut()
                .pending
                .push((id, Box::new(move |ctx: &mut dyn Ctx| ctx.with(f))));
        }
    }

    /// Runs `f` once part `P`, running now, is back; at once when it
    /// isn't running: for what a part sets off that reads the part itself,
    /// such as mission control opening on autopilot's board.
    pub fn when_back<P: Part>(&mut self, f: impl FnOnce(&mut dyn Ctx) + Send + 'static) {
        let id = TypeId::of::<P>();
        if self.parts().get_dyn(id).is_some() || !self.parts().has(id) {
            f(self);
        } else {
            self.parts_mut().pending.push((id, Box::new(f)));
        }
    }

    /// The calls that waited for a part, once it is back.
    pub(super) fn run_pending(&mut self, id: TypeId) {
        for run in self.parts_mut().pending_for(id) {
            run(self);
        }
    }

    /// A sender of part `P`'s events.
    pub fn to<P: Part>(&self) -> To<P> {
        To::new(self.queue())
    }
}

/// Every part's manifest, with the part it is: read once, from a registry
/// of its own, since a command's name is read where there is no server
/// (keys.json, the palette's tests).
pub fn manifests() -> &'static [(TypeId, Manifest)] {
    static MANIFESTS: std::sync::LazyLock<Vec<(TypeId, Manifest)>> =
        std::sync::LazyLock::new(|| {
            registry()
                .slots
                .iter()
                .map(|s| (s.id, (s.manifest)()))
                .collect()
        });
    &MANIFESTS
}

/// Every part's palette commands.
pub fn commands() -> impl Iterator<Item = &'static PaletteCommand> {
    manifests().iter().flat_map(|(_, m)| &m.palette)
}

/// The command keys.json and M-p name `name`, and the part it runs in: by
/// its name, a former one, or the prefix it begins with.
pub fn command(name: &str) -> Option<(TypeId, &'static PaletteCommand)> {
    manifests().iter().find_map(|(part, manifest)| {
        let named = |c: &&PaletteCommand| {
            c.name == name
                || c.formerly.iter().any(|f| f == name)
                || (c.name.ends_with(':') && name.starts_with(&c.name))
        };
        Some((*part, manifest.palette.iter().find(named)?))
    })
}

/// Whether a command's `When` holds now: its settings read as Settings
/// has them, a view as mission control shows it. An app's own command
/// (`InFront`) is never among the palette's rows: M-p lists it first,
/// from what the app in front offers (`palette::front_entries`).
pub fn holds(when: &When) -> bool {
    match when {
        When::Always => true,
        When::Never => false,
        When::Settings(names) => names
            .iter()
            .all(|n| crate::settings::Key::named(n).is_some_and(crate::settings::is_on)),
        When::View(slug) => crate::mission::views::slug_shows(slug),
        When::InFront(_) => false,
    }
}

/// A core part (ARCHITECTURE.md's "The parts"): its state is in the
/// registry and its work is the server's own methods, which reach the part
/// again, so its tick and its events run them through `Ctx` once it is back
/// (`when_back`): `core_part!(Type, "name", Event => method; tick: method)`.
macro_rules! core_part {
    ($part:ty, $name:literal, $event:ty => $on:ident $(; tick: $tick:ident)?) => {
        impl $crate::mux::part::Part for $part {
            fn name(&self) -> &'static str {
                $name
            }
            $(fn on_tick(&mut self, ctx: &mut dyn $crate::mux::part::Ctx) {
                ctx.when_back::<Self>(|ctx| ctx.$tick());
            })?
            fn on_event(
                &mut self,
                ctx: &mut dyn $crate::mux::part::Ctx,
                event: Box<dyn std::any::Any + Send>,
            ) {
                if let Ok(event) = event.downcast::<$event>() {
                    ctx.when_back::<Self>(move |ctx| ctx.$on(*event));
                }
            }
        }
    };
}
pub(crate) use core_part;

/// The server's parts, in the order they tick.
pub fn registry() -> Parts {
    let mut parts = Parts::default();
    // The core: the settings, presence, the tabs' names, the lookups, the
    // sidebar, the layout's save, mission control, the agents and the
    // notifications tick first, in this order, so what draws after what
    // stays as it was.
    parts.add(crate::mux::server::SettingsReload::default());
    parts.add(crate::presence::Watch::default());
    parts.add(crate::tabs::TabNames::default());
    parts.add(crate::sources::Sources::default());
    parts.add(crate::sidebar::Sidebar::default());
    parts.add(crate::mux::persist::Persist::default());
    parts.add(crate::mission::MissionState::default());
    parts.add(crate::agent::serve::Claudes);
    parts.add(crate::sidebar::serve::Notices::default());
    parts.add(crate::ui::Ui::default());
    parts.add(crate::mux::upgrade::Upgrade::default());
    parts.add(crate::mux::sixel::Sixel::new());
    parts.add(crate::mux::native::NativeClients::default());
    parts.add(crate::status::HeaderClock::default());
    parts.add(crate::mux::behind::Behind::default());
    #[cfg(feature = "coordinator")]
    parts.add(crate::coordinator::Coordinator::default());
    parts.add(crate::awake::Awake::default());
    parts.add(crate::health::Health::default());
    parts.add(crate::photos::Photos::default());
    parts.add(crate::day::slack_emoji::SlackEmojis::default());
    parts.add(crate::files::serve::Files::default());
    parts.add(crate::slots::Board::default());
    parts.add(crate::history::Histories::default());
    parts.add(crate::update::Updates::default());
    #[cfg(feature = "routines")]
    parts.add(crate::routines::Routines::default());
    parts.add(crate::usage::Usage::default());
    parts.add(crate::worktree_sweep::serve::Sweep::default());
    #[cfg(feature = "merge-queue")]
    parts.add(crate::merge_queue::serve::MergeQueue::default());
    #[cfg(feature = "phone")]
    parts.add(crate::phone::serve::Phone);
    parts.add(crate::remote::shown::Shown::default());
    parts.add(crate::mux::frontends::Frontends::default());
    parts.add(crate::day::Day::default());
    parts.add(crate::views::Views::default());
    parts.add(crate::notes::serve::Notes);
    parts.add(crate::diff::serve::Diff);
    parts.add(crate::code::serve::Code);
    #[cfg(feature = "browser")]
    parts.add(crate::browser::serve::Browser);
    parts.add(crate::extras::Extras::default());
    parts.add(crate::remote::serve::Remote);
    parts.add(crate::work::serve::StartWork);
    parts.add(crate::autopilot::Autopilot::default());
    parts
}

mod serve;

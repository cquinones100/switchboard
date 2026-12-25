//! The frontends that speak the core protocol (crates/protocol), each a
//! connection on the server's socket whose first message is the protocol's
//! `Hello` (`wire`), beside the terminals and the macOS app, which attach
//! with frames of their own (src/mux/proto.rs). The phone app speaks it alone
//! (src/phone/relay.rs), and the macOS app for its palette, beside the native
//! protocol, which still draws its window.
//!
//! - `wire`: the connection, a frame a message each way.
//! - `limits`: what each kind of frontend may see and do (`Welcome`), the
//!   phone no more than the phone app shows and does.
//! - `held`: the parts of the state as they were last sent, what changed in
//!   them, and the recent changes a frontend back within a few seconds is
//!   sent in place of the parts whole.
//! - `state`, `outside`, `views` (the Reopen view's rows in `reopens`),
//!   `conversation`, `grid`: each part built
//!   from what the server holds. What only a file says (a conversation, a
//!   note) is read off the server's task and comes back as an event.
//! - `ci`: the CI view's runs, and a failed check's log.
//! - `inbox`, `keys`: what those views' items tell beyond any view's.
//! - `notices`: the notifications' sources, and a notification whole.
//! - `restart`: Switchboard's own restart as it goes.
//! - `actions`, `options`: what can be done to a thing, and doing it.
//! - `asks`: the server's questions, and pairing a phone.
//! - `echo`: the keys typed whose echo is sent at once.
//! - `looking`: what a frontend has in front, the sizes it gives panes and
//!   what is typed into them.
//! - `handing`: what goes on in a new build of the server.
//!
//! The parts are worked out a moment after anything happens (`SETTLE`), at
//! most that often, and only those someone follows; a pane's screen as its
//! program draws, at most every `FRAME`, one limit for all of them, but for the
//! first a pane draws after a key or a paste typed in it, and the first that
//! moves the cursor when that one didn't, which go at once and alone (`echo`).
//! Working the parts out holds up a key typed meanwhile, so what every
//! row needs is worked out once for all (`state::Now`, `Server::menu_facts`). Two kinds of frontend may see
//! different things of one part, so each part is kept once for each
//! audience (`limits::Audience`) that follows it, and one change is
//! numbered for one audience: the numbers go up across the server's run,
//! skipping what a frontend isn't sent.
//!
//! A restart on a new build (src/mux/upgrade.rs) keeps the connections, the
//! numbers and the recent changes, unless the new build speaks another
//! version of the protocol, which it says before ending them. What it does
//! for the phone it shares with the phone app (src/remote), and needs
//! neither the phone app nor its settings.

mod actions;
mod asks;
mod calendar;
mod ci;
mod conversation;
mod echo;
mod grid;
mod handing;
mod held;
mod inbox;
mod keys;
mod limits;
mod looking;
mod notices;
mod options;
mod outside;
mod reopens;
mod resources;
mod restart;
mod slack;
mod state;
mod usage;
mod views;
mod wire;
mod work_map;

/// How the parts are made from what the server holds, for the phone app's
/// preview to give its made-up workspace the same way (src/demo/phone.rs).
#[cfg(all(feature = "phone", feature = "net"))]
pub(crate) mod making {
    pub(crate) use super::actions::phones_actions;
    pub(crate) use super::held::changes;
    pub(crate) use super::limits::Audience;
    pub(crate) use super::outside::{NOT_READ, note_of, pr_of, ticket_of};
    pub(crate) use super::state::{Beside, tabs_of};
    pub(crate) use super::usage::usage_of;
    pub(crate) use super::views::{run_of, view_of};
}

pub use handing::Handed;
pub use wire::{FIRST, serve};

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use switchboard_protocol::action::{Done, Job, Outcome};
use switchboard_protocol::frontend::{Frontend, Hello, Looking, Run, Wanted};
use switchboard_protocol::server::Reply;
use switchboard_protocol::state::{Holds, Notification, Part as Followed};
use switchboard_protocol::{FrontendMessage, RequestId, ServerMessage};
use tokio::sync::{mpsc, oneshot};

use crate::mux::PaneId;
use crate::mux::part::{Ctx, Part};
use crate::mux::server::{Answer, Event, Hold, Server};

use held::Kept;
use limits::Audience;

/// How long after a change the parts are worked out again, so a burst of
/// changes goes as one.
const SETTLE: Duration = Duration::from_millis(100);

/// The least time between two sendings of the panes' screens, a key's echo
/// aside (`echo`).
const FRAME: Duration = Duration::from_millis(16);

/// The most messages that wait on a frontend that doesn't read them, before
/// its connection ends: it connects again and is sent the parts whole.
const MOST_WAITING: usize = 10_000;

/// A connection, in the order they came.
pub(crate) type ConnectionId = u64;

/// What a connection's task, and what is read off the server's task, tell
/// the server.
#[derive(Debug)]
pub enum FrontendsEvent {
    Arrived {
        id: ConnectionId,
        hello: Hello,
        to: Sender,
    },
    Said(ConnectionId, FrontendMessage),
    Gone(ConnectionId),
    /// The parts are due to be worked out again.
    Publish,
    /// The slow ones put off are.
    PublishSlow,
    /// The screens are.
    Screens,
    /// Work off the task that answers what a frontend asked.
    Replied {
        to: ConnectionId,
        request: RequestId,
        reply: Reply,
    },
    Finished {
        to: ConnectionId,
        request: RequestId,
        outcome: Outcome,
    },
    Conversation(conversation::Read),
    Notes(HashMap<String, outside::NoteRead>),
    /// A notice the workspace told.
    Told(Box<Notification>),
    /// Something due after a while.
    Later(Later),
    AppCommands(HashMap<PaneId, Vec<switchboard_protocol::action::Choice>>),
}

/// Work on the server's task.
pub struct Later(Box<dyn FnOnce(&mut Server) + Send>);

impl std::fmt::Debug for Later {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Later")
    }
}

/// What is sent to one connection, counted until its task has written it.
#[derive(Clone, Debug)]
pub struct Sender {
    tx: mpsc::UnboundedSender<ServerMessage>,
    waiting: Arc<AtomicUsize>,
    /// For stopping it, and giving it back, as the server restarts.
    hold: mpsc::UnboundedSender<Hold>,
}

impl Sender {
    fn new() -> (
        Sender,
        mpsc::UnboundedReceiver<ServerMessage>,
        mpsc::UnboundedReceiver<Hold>,
    ) {
        let (tx, messages) = mpsc::unbounded_channel();
        let (hold, holds) = mpsc::unbounded_channel();
        let waiting = Arc::default();
        (Sender { tx, waiting, hold }, messages, holds)
    }

    /// Whether it went: false once the connection has ended, or has too
    /// much waiting.
    fn send(&self, message: ServerMessage) -> bool {
        self.waiting.fetch_add(1, Ordering::Relaxed) < MOST_WAITING && self.tx.send(message).is_ok()
    }
}

struct Connection {
    frontend: Frontend,
    to: Sender,
    follows: Vec<Followed>,
    looking: Option<Looking>,
    /// When something was last done in it, `None` for one only connected.
    used: Option<Instant>,
    /// Whether it can show notifications.
    notifies: bool,
    /// The address its own web view of each pane's page last said it is at.
    #[cfg(feature = "browser")]
    pages: HashMap<PaneId, String>,
    /// What it asked that is answered off the task and isn't yet, and
    /// whether with an outcome rather than a reply.
    asked: Vec<(RequestId, bool)>,
    /// Whether it reads nothing more, the server about to restart.
    paused: bool,
}

impl Connection {
    fn audience(&self) -> Audience {
        Audience::of(self.frontend)
    }

    /// Whether it runs on the computer, so using it is being there.
    fn on_the_computer(&self) -> bool {
        self.frontend != Frontend::Phone
    }

    /// Whether a pane is on its screen, and at what size.
    fn shows(&self, pane: PaneId) -> Option<(u16, u16)> {
        let shown = self.looking.as_ref()?.panes.iter();
        shown
            .filter(|s| s.pane.0 == pane.0)
            .map(|s| (s.cols.max(1), s.rows.max(1)))
            .next()
    }
}

/// The frontends connected, and what they were last sent.
pub struct Frontends {
    /// This run of the server, for `Welcome::run`.
    run: String,
    connections: BTreeMap<ConnectionId, Connection>,
    kept: Vec<Kept>,
    /// The number of the last change.
    change: u64,
    publish_due: bool,
    /// Whether the parts that take some working out are due again, apart so
    /// that they never put the others off.
    slow_due: bool,
    /// When the frontends were taken up from the build before.
    settling: Option<Instant>,
    screens_due: bool,
    screens_at: Option<Instant>,
    typed: echo::Typed,
    questions: BTreeMap<u64, asks::Pending>,
    jobs: Vec<Job>,
    next: u64,
    /// The conversations last read, by who reads them and their pane.
    conversations: HashMap<(Audience, PaneId), conversation::Known>,
    notes: outside::NotesRead,
    apps: state::AppsRead,
    /// What `app-notice` and the like told a frontend, newest last.
    told: VecDeque<Notification>,
    /// The panes at a frontend's size rather than their tab's, and that size.
    sized: HashMap<PaneId, (u16, u16)>,
}

impl Default for Frontends {
    fn default() -> Self {
        Frontends {
            run: format!("{}-{}", crate::util::now_ms(), std::process::id()),
            connections: BTreeMap::new(),
            kept: Vec::new(),
            change: 0,
            publish_due: false,
            slow_due: false,
            settling: None,
            screens_due: false,
            screens_at: None,
            typed: Default::default(),
            questions: BTreeMap::new(),
            jobs: Vec::new(),
            next: 1,
            conversations: HashMap::new(),
            notes: Default::default(),
            apps: Default::default(),
            told: VecDeque::new(),
            sized: HashMap::new(),
        }
    }
}

impl Frontends {
    /// The next number for a question or a job.
    fn number(&mut self) -> u64 {
        self.next += 1;
        self.next - 1
    }

    /// Whether anyone is connected, or was a moment ago.
    fn is_idle(&self) -> bool {
        self.connections.is_empty() && self.kept.is_empty()
    }

    /// Whether anyone follows a part, or did a moment ago.
    fn keeps(&self, part: &Followed) -> bool {
        self.kept.iter().any(|k| k.part == *part)
    }
}

impl Part for Frontends {
    fn name(&self) -> &'static str {
        "the core protocol's frontends"
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<FrontendsEvent>() {
            ctx.when_back::<Self>(move |ctx| ctx.frontends_event(*event));
        }
    }

    fn only_tells(&self, event: &(dyn std::any::Any + Send)) -> bool {
        matches!(
            event.downcast_ref(),
            Some(FrontendsEvent::Publish | FrontendsEvent::PublishSlow | FrontendsEvent::Screens)
        )
    }

    fn changed(&mut self, ctx: &mut dyn Ctx) {
        if self.is_idle() || self.publish_due {
            return;
        }
        self.publish_due = true;
        ctx.send_later(SETTLE, Event::to::<Frontends>(FrontendsEvent::Publish));
    }

    fn pane_closed(&mut self, pane: PaneId) {
        self.conversations.retain(|(_, of), _| *of != pane);
        self.sized.remove(&pane);
        self.typed.forget(pane);
    }
}

impl Server {
    pub(crate) fn frontends_event(&mut self, event: FrontendsEvent) {
        match event {
            FrontendsEvent::Arrived { id, hello, to } => self.frontend_arrived(id, hello, to),
            FrontendsEvent::Said(id, message) => self.frontend_said(id, message),
            FrontendsEvent::Gone(id) => self.frontend_gone(id),
            FrontendsEvent::Publish => {
                self.part_mut::<Frontends>().publish_due = false;
                self.frontends_publish();
            }
            FrontendsEvent::PublishSlow => {
                self.part_mut::<Frontends>().slow_due = false;
                self.frontends_publish();
            }
            FrontendsEvent::Screens => {
                self.part_mut::<Frontends>().screens_due = false;
                self.frontends_draw();
            }
            FrontendsEvent::Replied { to, request, reply } => {
                self.frontend_reply(to, request, reply);
            }
            FrontendsEvent::Finished {
                to,
                request,
                outcome,
            } => {
                self.frontend_outcome(to, request, outcome);
                self.frontends_changed();
            }
            FrontendsEvent::Told(told) => self.frontend_keeps_told(*told),
            FrontendsEvent::Later(later) => {
                (later.0)(self);
                self.frontends_changed();
            }
            FrontendsEvent::Conversation(read) => self.conversation_read(read),
            FrontendsEvent::Notes(read) => {
                if self.part_mut::<Frontends>().notes.answered(read) {
                    self.frontends_changed();
                }
            }
            FrontendsEvent::AppCommands(read) => {
                if self.part_mut::<Frontends>().apps.answered(read) {
                    self.frontends_changed();
                }
            }
        }
    }

    /// Has the parts worked out again in a moment, for what no event of the
    /// server's told the part of.
    fn frontends_changed(&mut self) {
        self.with(|f: &mut Frontends, ctx| f.changed(ctx));
    }

    fn frontend_arrived(&mut self, id: ConnectionId, hello: Hello, to: Sender) {
        let audience = Audience::of(hello.frontend);
        let welcome = self.frontend_welcome(audience);
        let follows: Vec<Followed> = hello
            .parts
            .into_iter()
            .filter(|p| limits::is_sent(audience, p))
            .collect();
        to.send(ServerMessage::Welcome(welcome));
        self.part_mut::<Frontends>().connections.insert(
            id,
            Connection {
                frontend: hello.frontend,
                to,
                follows: Vec::new(),
                looking: None,
                used: None,
                notifies: false,
                #[cfg(feature = "browser")]
                pages: HashMap::new(),
                asked: Vec::new(),
                paused: false,
            },
        );
        self.frontend_follows(id, follows, hello.last.as_ref());
    }

    fn frontend_gone(&mut self, id: ConnectionId) {
        let Some(gone) = self.part_mut::<Frontends>().connections.remove(&id) else {
            return;
        };
        self.frontend_questions_dropped(id);
        self.frontend_sizes_again(gone.looking.as_ref());
        self.frontends_sizes_kept();
    }

    fn frontend_said(&mut self, id: ConnectionId, message: FrontendMessage) {
        let Some(audience) = self
            .part::<Frontends>()
            .connections
            .get(&id)
            .map(Connection::audience)
        else {
            return;
        };
        if let Err(why) = limits::turned_off(audience) {
            return self.frontend_refused(id, message, why);
        }
        match message {
            // Said once, as the connection starts.
            FrontendMessage::Hello(_) => {}
            FrontendMessage::Follow { request, parts } => {
                let refused = parts
                    .iter()
                    .find_map(|p| self.may_follow(audience, p).err());
                match refused {
                    Some(why) => self.frontend_outcome(id, request, Outcome::Refused { why }),
                    None => self.frontend_follows(id, parts, None),
                }
            }
            FrontendMessage::Ask { request, wanted } => {
                self.frontend_asked(id, audience, request, wanted);
            }
            FrontendMessage::Run(run) => {
                self.frontend_used(id);
                if let Some(outcome) = self.frontend_run(id, audience, &run, false) {
                    self.frontend_outcome(id, run.request, outcome);
                }
                self.frontends_changed();
            }
            FrontendMessage::Answer {
                request,
                question,
                answer,
            } => {
                self.frontend_used(id);
                if let Some(outcome) = self.frontend_answered(id, request.clone(), question, answer)
                {
                    self.frontend_outcome(id, request, outcome);
                }
                self.frontends_changed();
            }
            FrontendMessage::Looking(looking) => self.frontend_looking(id, looking),
            FrontendMessage::Input { pane, input } => {
                self.frontend_input(id, audience, PaneId(pane.0), input);
            }
            FrontendMessage::Notifications { shows } => {
                if let Some(c) = self.part_mut::<Frontends>().connections.get_mut(&id) {
                    c.notifies = shows;
                }
            }
            FrontendMessage::Page { pane, address } => {
                self.frontend_page(id, pane.map(|p| PaneId(p.0)), &address);
            }
            FrontendMessage::Picture { request, data, .. } => {
                self.frontend_picture(id, request, data);
            }
        }
    }

    /// Refuses a message whatever it asks; one that takes no answer goes
    /// nowhere.
    fn frontend_refused(&mut self, id: ConnectionId, message: FrontendMessage, why: String) {
        match message {
            FrontendMessage::Follow { request, .. }
            | FrontendMessage::Answer { request, .. }
            | FrontendMessage::Run(Run { request, .. }) => {
                self.frontend_outcome(id, request, Outcome::Refused { why });
            }
            FrontendMessage::Ask { request, .. } | FrontendMessage::Picture { request, .. } => {
                self.frontend_reply(id, request, Reply::Refused { why });
            }
            _ => {}
        }
    }

    fn frontend_asked(
        &mut self,
        id: ConnectionId,
        audience: Audience,
        request: RequestId,
        wanted: Wanted,
    ) {
        let reply = match wanted {
            Wanted::History { pane, first, rows } => {
                self.pane_history(audience, PaneId(pane.0), first, rows)
            }
            Wanted::Earlier { pane, before } => {
                self.conversation_before(id, audience, request.clone(), PaneId(pane.0), before)
            }
            Wanted::Pr { pr } => self.whole_pr(id, audience, request.clone(), &pr),
            Wanted::Ticket { ticket } => self.whole_ticket(id, audience, request.clone(), &ticket),
            Wanted::Note { note } => self.whole_note(id, audience, request.clone(), &note),
            Wanted::Picture { picture } => {
                self.whole_picture(id, audience, request.clone(), picture)
            }
            Wanted::CheckLog { item, check } => self.check_log(audience, &item, &check),
            Wanted::Process { pid } => self.process_detail(audience, pid),
            Wanted::LastScreen { item } => self.last_screen(id, audience, request.clone(), item),
            Wanted::SlackThread { item } => self.slack_thread(audience, &item),
            Wanted::Notice { item } => self.whole_notice(audience, &item),
            Wanted::Offers { on } => self.offers_asked(id, audience, request.clone(), &on),
        };
        match reply {
            Ok(Some(reply)) => self.frontend_reply(id, request, reply),
            // Answered once what it takes has been read.
            Ok(None) => {}
            Err(why) => self.frontend_reply(id, request, Reply::Refused { why }),
        }
    }

    /// Sends a connection a message, ending one that has too much waiting.
    fn frontend_send(&mut self, id: ConnectionId, message: ServerMessage) {
        let sent = self
            .part::<Frontends>()
            .connections
            .get(&id)
            .is_none_or(|c| c.to.send(message));
        if !sent {
            self.frontend_gone(id);
        }
    }

    fn frontend_reply(&mut self, id: ConnectionId, request: RequestId, reply: Reply) {
        self.frontend_answers(id, &(request.clone(), false));
        self.frontend_send(id, ServerMessage::Reply { request, reply });
    }

    fn frontend_outcome(&mut self, id: ConnectionId, request: RequestId, outcome: Outcome) {
        self.frontend_answers(id, &(request.clone(), true));
        self.frontend_send(id, ServerMessage::Outcome { request, outcome });
    }

    /// Something asked is to be answered off the server's task.
    fn frontend_awaits(&mut self, id: ConnectionId, asked: (RequestId, bool)) {
        if let Some(c) = self.part_mut::<Frontends>().connections.get_mut(&id) {
            c.asked.push(asked);
        }
    }

    fn frontend_answers(&mut self, id: ConnectionId, asked: &(RequestId, bool)) {
        if let Some(c) = self.part_mut::<Frontends>().connections.get_mut(&id) {
            c.asked.retain(|a| a != asked);
        }
    }

    /// Reads something off the server's task and answers with it.
    fn frontend_reads(
        &mut self,
        to: ConnectionId,
        request: RequestId,
        read: impl FnOnce() -> Result<Reply, String> + Send + 'static,
    ) {
        self.frontend_awaits(to, (request.clone(), false));
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let reply = read().unwrap_or_else(|why| Reply::Refused { why });
            let _ = tx.send(Event::to::<Frontends>(FrontendsEvent::Replied {
                to,
                request,
                reply,
            }));
        });
    }

    /// Answers an action once a command of the server's, which answers off
    /// its task, has: `done` makes what it leaves the frontend to do of what
    /// it printed.
    fn frontend_finishes(
        &mut self,
        to: ConnectionId,
        request: RequestId,
        done: impl FnOnce(String) -> Done + Send + 'static,
    ) -> oneshot::Sender<Answer> {
        self.frontend_awaits(to, (request.clone(), true));
        let (reply, answered) = oneshot::channel();
        let tx = self.tx.clone();
        tokio::spawn(async move {
            let outcome = match answered.await {
                Ok(Answer::Reply(r)) if r.code == 0 => Outcome::Done(done(r.stdout)),
                Ok(Answer::Reply(r)) => Outcome::Refused {
                    why: r.stderr.trim().to_string(),
                },
                _ => Outcome::Refused {
                    why: "It wasn't answered.".into(),
                },
            };
            let _ = tx.send(Event::to::<Frontends>(FrontendsEvent::Finished {
                to,
                request,
                outcome,
            }));
        });
        reply
    }

    /// A part whole, as an audience sees it now: `None` for one not known
    /// yet (a conversation still being read).
    fn part_now(
        &mut self,
        audience: Audience,
        part: &Followed,
        now: &mut state::Now,
    ) -> Option<Holds> {
        // Whichever way it came to be asked for (a hello names what may only
        // be seen later).
        self.may_follow(audience, part).ok()?;
        Some(match part {
            Followed::Tabs => self.tabs_part(audience, now),
            Followed::Panes => Holds::Panes {
                panes: self.panes_part(audience, now),
            },
            Followed::Prompts => Holds::Prompts {
                prompts: self.prompts_part(audience, now),
            },
            Followed::Grid { pane } => Holds::Grid {
                grid: self.pane_grid(audience, PaneId(pane.0))?,
            },
            Followed::Conversation { pane } => Holds::Conversation {
                conversation: self.conversation_part(audience, PaneId(pane.0), now)?,
            },
            Followed::Prs => Holds::Prs {
                prs: self.prs_part(audience, now),
            },
            Followed::Tickets => Holds::Tickets {
                tickets: self.tickets_part(audience, now),
            },
            Followed::Notes => Holds::Notes {
                notes: self.notes_part(audience, now)?,
            },
            Followed::Views => Holds::Views {
                views: self.views_part(audience, now),
            },
            Followed::Notifications => Holds::Notifications {
                notifications: self.notifications_part(audience),
            },
            Followed::Settings => Holds::Settings {
                settings: self.settings_part(),
            },
            Followed::Actions => Holds::Actions {
                actions: self.actions_part(audience),
            },
            Followed::Jobs => Holds::Jobs {
                jobs: self.part::<Frontends>().jobs.clone(),
            },
            Followed::Restart => Holds::Restart {
                restart: self.restart_part(),
            },
        })
    }
}

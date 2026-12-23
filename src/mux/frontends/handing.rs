//! The connections across `switchboard upgrade` (src/mux/upgrade.rs): each
//! goes on in the new build as it was, its bytes half read or written with
//! it, and the parts as they were last sent with the changes kept, so its
//! frontend goes on being sent only what changes and one that lost its
//! connection meanwhile only what it missed.
//!
//! What is written in the protocol's own types is kept apart, as plain JSON
//! (`HandedConnection::says`, `Handed::holds`), and read only by a build
//! that speaks the version it was written in: any other tells each frontend
//! its own version, ends the connection, and keeps nothing but the numbers.
//!
//! A question was the old build's: it is withdrawn. So is what was asked and
//! not answered yet, whose work ended with the old build, and a job.

use std::os::fd::{AsRawFd, FromRawFd, RawFd};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use switchboard_protocol::action::{Choice, End, Job, Outcome};
use switchboard_protocol::frontend::{Frontend, Looking};
use switchboard_protocol::server::Reply;
use switchboard_protocol::state::{Notification, Part as Followed};
use switchboard_protocol::{QuestionId, RequestId, ServerMessage, VERSION};
use tokio::sync::oneshot;

use super::held::{HandedKept, SETTLED, SOURCES_ANSWER};
use super::{Connection, ConnectionId, Frontends, wire};
use crate::mux::server::{Held, Hold, Server};
use crate::mux::{PaneId, pty};
use crate::sources::Sources;

/// How long a connection has to be given back.
const GIVEN_BACK: Duration = Duration::from_secs(2);

/// The frontends, handed over.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Handed {
    run: String,
    change: u64,
    next: u64,
    /// The protocol's version `holds` is written in.
    protocol: u32,
    pub(super) connections: Vec<HandedConnection>,
    /// `Holding`.
    holds: Value,
    /// What the lookups last said, which the parts are worked out from.
    #[serde(default)]
    lookups: crate::sources::Handed,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct HandedConnection {
    id: ConnectionId,
    fd: RawFd,
    /// The protocol's version it speaks.
    protocol: u32,
    input: Vec<u8>,
    output: Vec<u8>,
    idle_ms: Option<u64>,
    notifies: bool,
    questions: Vec<u64>,
    /// `Says`.
    says: Value,
}

/// What a frontend said of itself.
#[derive(Serialize, Deserialize)]
struct Says {
    frontend: Frontend,
    follows: Vec<Followed>,
    looking: Option<Looking>,
    /// What it asked that isn't answered yet, and whether by an outcome.
    asked: Vec<(RequestId, bool)>,
}

#[derive(Default, Serialize, Deserialize)]
struct Holding {
    kept: Vec<HandedKept>,
    told: Vec<Notification>,
    jobs: Vec<Job>,
    /// What the lists say of the tickets no lookup holds, and what the apps
    /// in panes offer.
    tickets: super::outside::TicketsRead,
    apps: Vec<(PaneId, Vec<Choice>)>,
}

impl Handed {
    pub fn fds(&self) -> impl Iterator<Item = RawFd> {
        self.connections.iter().map(|c| c.fd)
    }
}

/// Something of the protocol's as JSON; its types always are.
fn json(of: &impl Serialize) -> Value {
    serde_json::to_value(of).unwrap_or_default()
}

impl Server {
    /// Has the connections read nothing more: what is sent meanwhile waits
    /// in their sockets for the new build.
    pub(in crate::mux) fn frontends_pause(&mut self) {
        for c in self.part_mut::<Frontends>().connections.values_mut() {
            if !std::mem::replace(&mut c.paused, true) {
                let _ = c.to.hold.send(Hold::Pause);
            }
        }
    }

    /// Every connection, given back by its task once what is queued for it
    /// is written (for a moment at most); one that doesn't answer is ended.
    pub(in crate::mux) async fn frontends_given_back(&mut self) -> Vec<(ConnectionId, Held)> {
        let mut asked = Vec::new();
        for (id, c) in &self.part::<Frontends>().connections {
            let (tx, rx) = oneshot::channel();
            let _ = c.to.hold.send(Hold::Give(tx));
            asked.push((*id, rx));
        }
        let mut held = Vec::new();
        for (id, rx) in asked {
            match tokio::time::timeout(GIVEN_BACK, rx).await {
                Ok(Ok(Some(back))) => held.push((id, back)),
                _ => self.frontend_gone(id),
            }
        }
        held
    }

    /// After a handover that didn't happen: the connections are served
    /// again, those given back (`held`) or only paused.
    pub(in crate::mux) fn frontends_resume(&mut self, held: Vec<(ConnectionId, Held)>) {
        for (id, held) in held {
            let to = wire::serve_again(held, id, self.tx.clone());
            let Some(c) = self.part_mut::<Frontends>().connections.get_mut(&id) else {
                continue;
            };
            match to {
                Ok(to) => c.to = to,
                Err(e) => {
                    eprintln!("switchboard server: taking a frontend up again: {e}");
                    self.frontend_gone(id);
                }
            }
        }
        for c in self.part_mut::<Frontends>().connections.values_mut() {
            c.paused = false;
            let _ = c.to.hold.send(Hold::Resume);
        }
    }

    pub(in crate::mux) fn frontends_hand_over(&self, held: &[(ConnectionId, Held)]) -> Handed {
        let f = self.part::<Frontends>();
        let connections = held.iter().filter_map(|(id, held)| {
            let c = f.connections.get(id)?;
            let asked = f.questions.iter().filter(|(_, q)| q.is_for(*id));
            Some(HandedConnection {
                id: *id,
                fd: held.stream.as_raw_fd(),
                protocol: VERSION,
                input: held.input.clone(),
                output: held.output.clone(),
                idle_ms: c.used.map(|at| at.elapsed().as_millis() as u64),
                notifies: c.notifies,
                questions: asked.map(|(id, _)| *id).collect(),
                says: json(&Says {
                    frontend: c.frontend,
                    follows: c.follows.clone(),
                    looking: c.looking.clone(),
                    asked: c.asked.clone(),
                }),
            })
        });
        Handed {
            run: f.run.clone(),
            change: f.change,
            next: f.next,
            protocol: VERSION,
            connections: connections.collect(),
            lookups: self.part::<Sources>().handed(),
            holds: json(&Holding {
                kept: f.kept.iter().map(HandedKept::from).collect(),
                told: f.told.iter().cloned().collect(),
                jobs: f.jobs.clone(),
                tickets: f.notes.tickets_read(),
                apps: f.apps.handed(),
            }),
        }
    }

    /// Takes the connections up from the build before, once the tabs, the
    /// panes and the terminals are.
    pub(in crate::mux) fn frontends_take_up(&mut self, handed: Handed) {
        // From a build with none.
        if handed.run.is_empty() {
            return;
        }
        let holds: Holding = (handed.protocol == VERSION)
            .then(|| serde_json::from_value(handed.holds).ok())
            .flatten()
            .unwrap_or_default();
        self.part_mut::<Sources>().take_up(handed.lookups);
        let f = self.part_mut::<Frontends>();
        (f.run, f.change, f.next) = (handed.run, handed.change, handed.next);
        f.kept = holds.kept.into_iter().map(HandedKept::taken_up).collect();
        f.told = holds.told.into();
        f.notes.take_up(holds.tickets);
        f.apps.answered(holds.apps.into_iter().collect());
        f.settling = Some(Instant::now());
        let ended = holds.jobs.into_iter().map(|job| Job {
            end: job.end.or(Some(End::Failed {
                why: "Switchboard restarted before it was done.".into(),
            })),
            ..job
        });
        f.jobs = ended.collect();
        let jobs: Vec<_> = f.jobs.iter().map(|j| j.id.clone()).collect();
        jobs.iter().for_each(|job| self.frontend_job_leaves(job));
        // Which panes run Claude, what a phone's parts are held to, before the
        // tick that reads it.
        self.sidebar_read();
        for connection in handed.connections {
            self.frontend_taken_up(connection);
        }
        let looking = self.part::<Frontends>().connections.values();
        let looking: Vec<Looking> = looking.filter_map(|c| c.looking.clone()).collect();
        for looking in &looking {
            self.frontend_sizes_again(Some(looking));
        }
        self.frontends_changed();
        self.frontends_later(SETTLED, Self::frontends_changed);
        self.frontends_later(SOURCES_ANSWER, Self::frontends_changed);
        self.frontends_draw();
    }

    fn frontend_taken_up(&mut self, handed: HandedConnection) {
        if !pty::is_open(handed.fd) {
            return;
        }
        let _ = pty::set_cloexec(handed.fd, true);
        // SAFETY: handed over open, and owned by nothing else here.
        let stream = unsafe { std::os::unix::net::UnixStream::from_raw_fd(handed.fd) };
        let held = Held {
            stream,
            input: handed.input,
            output: handed.output,
        };
        let id = handed.id;
        let to = match wire::serve_again(held, id, self.tx.clone()) {
            Ok(to) => to,
            Err(e) => {
                eprintln!("switchboard server: taking a frontend up: {e}");
                return;
            }
        };
        let says: Option<Says> = (handed.protocol == VERSION)
            .then(|| serde_json::from_value(handed.says).ok())
            .flatten();
        let Some(says) = says else {
            // Ended once it is written, as its sender goes.
            to.send(ServerMessage::Version { version: VERSION });
            return;
        };
        let connection = Connection {
            frontend: says.frontend,
            to,
            follows: says.follows,
            looking: says.looking,
            used: handed.idle_ms.and_then(|idle| {
                let now = Instant::now();
                now.checked_sub(Duration::from_millis(idle)).or(Some(now))
            }),
            notifies: handed.notifies,
            #[cfg(feature = "browser")]
            pages: std::collections::HashMap::new(),
            asked: Vec::new(),
            paused: false,
        };
        let f = self.part_mut::<Frontends>();
        f.connections.insert(id, connection);
        for question in handed.questions {
            let question = QuestionId(question);
            self.frontend_send(id, ServerMessage::QuestionGone { question });
        }
        for (request, is_run) in says.asked {
            let why = "Switchboard restarted before it could say how that went.".to_string();
            if is_run {
                self.frontend_outcome(id, request, Outcome::Refused { why });
            } else {
                self.frontend_reply(id, request, Reply::Refused { why });
            }
        }
    }
}

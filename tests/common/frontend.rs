//! A frontend of the core protocol for the tests: a connection to a test's
//! server that speaks the protocol crate's own types, a frame a message
//! (src/mux/frontends/wire.rs), and a phone, which keeps what it is sent.

use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use switchboard_protocol::action::{Outcome, Target};
use switchboard_protocol::frontend::{
    Frontend, FrontendMessage, Hello, Last, Looking, OnScreen, Run, Wanted,
};
use switchboard_protocol::server::{Change, Reply, ServerMessage, Welcome};
use switchboard_protocol::state::{Holds, Part, View};
use switchboard_protocol::{ItemId, PaneId, RequestId, TAG, TabId, VERSION};

use super::TestServer;

/// Waits this long at most for what is read. macOS refuses it once the server
/// has closed the connection, when nothing waits.
fn set_timeout(stream: &UnixStream, timeout: Duration) {
    let _ = stream.set_read_timeout(Some(timeout));
}

/// A connection to a test's server, with what is read of the next frame.
pub struct Wire {
    stream: UnixStream,
    read: Vec<u8>,
}

impl Wire {
    pub fn open(server: &TestServer) -> Wire {
        let stream = UnixStream::connect(server.socket()).unwrap();
        let read = Vec::new();
        Wire { stream, read }
    }

    pub fn say(&mut self, message: &impl serde::Serialize) {
        let payload = serde_json::to_vec(message).unwrap();
        let length = u32::try_from(payload.len()).unwrap().to_be_bytes();
        let frame = [&[TAG][..], &length, &payload].concat();
        self.stream.write_all(&frame).unwrap();
    }

    /// The next message, `None` at the connection's end or `until`.
    pub fn next(&mut self, until: Instant) -> Option<ServerMessage> {
        loop {
            if let Some(header) = self.read.get(..5) {
                assert_eq!(header[0], TAG);
                let length = u32::from_be_bytes(header[1..].try_into().unwrap()) as usize;
                if self.read.len() >= 5 + length {
                    let frame: Vec<u8> = self.read.drain(..5 + length).collect();
                    return Some(serde_json::from_slice(&frame[5..]).unwrap());
                }
            }
            let left = until.saturating_duration_since(Instant::now());
            let timeout = left.max(Duration::from_millis(1));
            set_timeout(&self.stream, timeout);
            let mut buf = [0; 16 * 1024];
            match self.stream.read(&mut buf) {
                Ok(0) | Err(_) => return None,
                Ok(n) => self.read.extend_from_slice(&buf[..n]),
            }
        }
    }

    /// Whether the server ended the connection, everything read.
    pub fn has_ended(&mut self) -> bool {
        let until = super::deadline(Duration::from_secs(10));
        let left = until.saturating_duration_since(Instant::now());
        set_timeout(&self.stream, left);
        self.read.is_empty() && matches!(self.stream.read(&mut [0; 1]), Ok(0))
    }
}

/// A frontend connected to a test's server.
pub struct TestFrontend {
    pub wire: Wire,
    pub welcome: Welcome,
    pub asked: u64,
    /// The number of the last change or state sent.
    pub change: u64,
    /// Messages read while waiting for another.
    pub read: Vec<ServerMessage>,
}

impl TestFrontend {
    pub fn connect(server: &TestServer, frontend: Frontend, parts: &[Part]) -> TestFrontend {
        TestFrontend::connect_again(server, frontend, parts, None)
    }

    pub fn connect_again(
        server: &TestServer,
        frontend: Frontend,
        parts: &[Part],
        last: Option<Last>,
    ) -> TestFrontend {
        let mut wire = Wire::open(server);
        let hello = Hello {
            frontend,
            version: VERSION,
            parts: parts.to_vec(),
            last,
        };
        wire.say(&FrontendMessage::Hello(hello));
        let until = super::deadline(Duration::from_secs(10));
        let Some(ServerMessage::Welcome(welcome)) = wire.next(until) else {
            panic!("no welcome: {}", server.log());
        };
        TestFrontend {
            wire,
            welcome,
            asked: 0,
            change: 0,
            read: Vec::new(),
        }
    }

    pub fn say(&mut self, message: FrontendMessage) {
        self.wire.say(&message);
    }

    /// The first message `pick` takes, those before it kept for later.
    pub fn wait<T>(&mut self, what: &str, pick: impl Fn(&ServerMessage) -> Option<T>) -> T {
        if let Some(at) = self.read.iter().position(|m| pick(m).is_some()) {
            return pick(&self.read.remove(at)).unwrap();
        }
        let until = super::deadline(Duration::from_secs(15));
        while let Some(message) = self.wire.next(until) {
            if let ServerMessage::Changed { change, .. } = &message {
                assert!(*change > self.change, "the numbers only go up");
            }
            if let ServerMessage::Changed { change, .. } | ServerMessage::State { change, .. } =
                &message
            {
                self.change = *change;
            }
            if let Some(found) = pick(&message) {
                return found;
            }
            self.read.push(message);
        }
        panic!("timed out waiting for {what}; read {:#?}", self.read);
    }

    pub fn state<T>(&mut self, what: &str, pick: impl Fn(&Holds) -> Option<T>) -> T {
        self.wait(what, |m| match m {
            ServerMessage::State { parts, .. } => parts.iter().find_map(&pick),
            _ => None,
        })
    }

    pub fn changed<T>(&mut self, what: &str, pick: impl Fn(&Change) -> Option<T>) -> T {
        self.wait(what, |m| match m {
            ServerMessage::Changed { to, .. } => pick(to),
            _ => None,
        })
    }

    pub fn run(&mut self, action: &str, on: Target, given: &[(&str, &str)]) -> Outcome {
        self.asked += 1;
        let given = given
            .iter()
            .map(|(k, v)| (k.to_string(), vec![v.to_string()]))
            .collect();
        self.say(FrontendMessage::Run(Run {
            request: RequestId(self.asked),
            action: action.into(),
            on,
            given,
        }));
        self.outcome()
    }

    /// The item of a view it follows whose title or detail has these words,
    /// once it is listed.
    pub fn item(&mut self, view: &str, words: &str) -> ItemId {
        let row = |views: &[View]| {
            let view = views.iter().find(|v| v.id.0 == view)?;
            let mut items = view.groups.iter().flat_map(|g| &g.items);
            let has = |i: &&switchboard_protocol::state::Item| {
                i.title.contains(words) || i.detail.contains(words)
            };
            Some(items.find(has)?.id.clone())
        };
        self.wait("an item", |m| match m {
            ServerMessage::State { parts, .. } => parts.iter().find_map(|p| match p {
                Holds::Views { views } => row(views),
                _ => None,
            }),
            ServerMessage::Changed { to, .. } => match &**to {
                Change::View { view } => row(std::slice::from_ref(view)),
                _ => None,
            },
            _ => None,
        })
    }

    pub fn outcome(&mut self) -> Outcome {
        let asked = RequestId(self.asked);
        self.wait("an outcome", |m| match m {
            ServerMessage::Outcome { request, outcome } if *request == asked => {
                Some(outcome.clone())
            }
            _ => None,
        })
    }

    pub fn ask(&mut self, wanted: Wanted) -> Reply {
        self.asked += 1;
        let request = RequestId(self.asked);
        self.say(FrontendMessage::Ask {
            request: request.clone(),
            wanted,
        });
        self.wait("a reply", |m| match m {
            ServerMessage::Reply { request: of, reply } if *of == request => Some(reply.clone()),
            _ => None,
        })
    }

    pub fn looks(&mut self, tab: &TabId, panes: &[(&PaneId, u16, u16)]) {
        let panes = panes.iter().map(|(pane, cols, rows)| OnScreen {
            pane: (*pane).clone(),
            cols: *cols,
            rows: *rows,
        });
        self.say(FrontendMessage::Looking(Looking {
            tab: Some(tab.clone()),
            focused: true,
            panes: panes.collect(),
        }));
    }
}

pub fn refused(outcome: Outcome) -> String {
    match outcome {
        Outcome::Refused { why } => why,
        other => panic!("not refused: {other:?}"),
    }
}

/// The phone app's connection: the parts it follows, folded as the app folds
/// them, each part's things under its name (`held["tabs"]`), the followed
/// conversation under `conversation`.
pub struct Phone {
    pub frontend: TestFrontend,
    pub held: Value,
}

/// The parts the phone app follows whatever shows.
const FOLLOWED: [Part; 8] = [
    Part::Tabs,
    Part::Panes,
    Part::Prompts,
    Part::Prs,
    Part::Tickets,
    Part::Notes,
    Part::Views,
    Part::Actions,
];

impl Phone {
    /// Connected, the tabs and what they show sent.
    pub fn connect(server: &TestServer) -> Phone {
        let frontend = TestFrontend::connect(server, Frontend::Phone, &FOLLOWED);
        let mut phone = Phone {
            frontend,
            held: json!({}),
        };
        phone.until("its parts", |held| held["tabs"].is_array());
        phone
    }

    /// Follows a pane's conversation too, as its channel does while open.
    pub fn follow(&mut self, pane: &str) {
        let pane = PaneId(pane.trim_start_matches('%').parse().unwrap());
        self.frontend.asked += 1;
        self.frontend.say(FrontendMessage::Follow {
            request: RequestId(self.frontend.asked),
            parts: [&FOLLOWED[..], &[Part::Conversation { pane }]].concat(),
        });
    }

    /// What it holds once `is_it` takes it.
    pub fn until(&mut self, what: &str, is_it: impl Fn(&Value) -> bool) -> Value {
        for message in std::mem::take(&mut self.frontend.read) {
            self.hold(message);
        }
        let until = super::deadline(Duration::from_secs(15));
        while !is_it(&self.held) {
            let Some(message) = self.frontend.wire.next(until) else {
                panic!("timed out waiting for {what}; held {:#}", self.held);
            };
            self.hold(message);
        }
        self.held.clone()
    }

    pub fn run(&mut self, action: &str, on: Value, given: &[(&str, &str)]) -> Outcome {
        let on: Target = serde_json::from_value(on).unwrap();
        self.frontend.run(action, on, given)
    }

    pub fn ask(&mut self, wanted: Value) -> Value {
        let wanted: Wanted = serde_json::from_value(wanted).unwrap();
        serde_json::to_value(self.frontend.ask(wanted)).unwrap()
    }

    fn hold(&mut self, message: ServerMessage) {
        match serde_json::to_value(message).unwrap() {
            m if m["type"] == "state" => {
                let parts = m["parts"].as_array().unwrap();
                parts.iter().for_each(|part| self.hold_whole(part));
            }
            m if m["type"] == "changed" => self.hold_change(&m["to"]),
            _ => {}
        }
    }

    fn hold_whole(&mut self, part: &Value) {
        let kind = part["type"].as_str().unwrap();
        self.held[kind] = part[kind].clone();
        if kind == "tabs" {
            self.held["groups"] = part["groups"].clone();
        }
    }

    fn hold_change(&mut self, to: &Value) {
        let kind = to["type"].as_str().unwrap();
        let (thing, is_gone) = match kind.strip_suffix("_gone") {
            Some(thing) => (thing, true),
            None => (kind, false),
        };
        match kind {
            "whole" => return self.hold_whole(&to["part"]),
            "groups" | "actions" => {
                self.held[kind] = to[kind].clone();
                return;
            }
            "said" => {
                let all = self.held["conversation"]["messages"].as_array_mut();
                all.unwrap()
                    .extend(to["messages"].as_array().unwrap().clone());
                return;
            }
            _ => {}
        }
        let id = if is_gone {
            &to[thing]
        } else {
            &to[thing]["id"]
        };
        let Some(all) = self.held[format!("{thing}s")].as_array_mut() else {
            return;
        };
        let at = all.iter().position(|t| t["id"] == *id);
        match (at, is_gone) {
            (Some(at), true) => drop(all.remove(at)),
            (Some(at), false) => all[at] = to[thing].clone(),
            (None, true) => {}
            (None, false) => all.push(to[thing].clone()),
        }
    }
}

/// What an action done says.
pub fn said(outcome: Outcome) -> String {
    match outcome {
        Outcome::Done(done) => done.say.unwrap_or_default(),
        other => panic!("not done: {other:?}"),
    }
}

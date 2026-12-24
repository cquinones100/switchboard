//! The phone app's connections to the server, in the core protocol
//! (`switchboard_protocol`), as a `phone` frontend: the server alone says what
//! a phone may see and do (src/mux/frontends/limits.rs). What an app says is
//! sent on when it is a thing an app says at all (`Streams::say`), and what
//! the server says is passed on unread.
//!
//! Each app open on a phone has a connection of its own (`Streams`), made
//! as it opens its event stream with the `Hello` the app gives, so one back
//! within a few seconds is sent only what it missed. What the server says
//! goes to the app over that stream, several messages an event where they
//! come together; what the app says comes as requests, each naming its
//! stream.
//!
//! The process has one more of its own (`Standing`), which follows the tabs
//! whether or not an app is open: a tab that starts waiting, and a reminder
//! that comes due, is known from its states. It also asks what no app's
//! stream can: a phone paired, which has no stream yet, and a picture sent
//! by an app or drawn in it, each a request of its own.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use anyhow::{Result, anyhow, bail};
use serde::{Deserialize, Serialize};
use switchboard_protocol::action::{Outcome, names};
use switchboard_protocol::frontend::{Frontend, FrontendMessage, Hello, Last};
use switchboard_protocol::server::{Change, Reply, ServerMessage};
use switchboard_protocol::state::{Holds, Part, Tab};
use switchboard_protocol::{RequestId, VERSION};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::sync::{mpsc, oneshot, watch};

use crate::mux::{proto, socket};
use crate::util;

/// How long the server is given before trying again when it can't be
/// reached.
pub const RETRY: Duration = Duration::from_secs(2);

/// How many of the server's messages wait for a phone slow to take them
/// before the server is read no further.
const WAITING: usize = 256;

/// What the server sends together (a welcome and the parts after it) goes to
/// the app as one event: how long the next message is waited for, and the
/// most in one.
const TOGETHER: Duration = Duration::from_millis(20);
const MOST_TOGETHER: usize = 200;

/// How long an answer to what the process itself asks is waited for.
const ANSWER_WAIT: Duration = Duration::from_secs(60);

/// Why the app is told what it asks can't be done with no server to ask.
pub const DOWN: &str = "Switchboard isn't running";

fn held<T>(of: &Mutex<T>) -> MutexGuard<'_, T> {
    of.lock().unwrap_or_else(|e| e.into_inner())
}

/// A connection to the server: what is sent, and each message of the
/// server's as its JSON. It ends as either half is let go of.
pub struct Connection {
    pub to: mpsc::UnboundedSender<FrontendMessage>,
    pub from: mpsc::Receiver<String>,
}

/// Connects to the server at a socket as a phone.
pub async fn connect(server: &Path, parts: Vec<Part>, last: Option<Last>) -> Result<Connection> {
    let stream = tokio::net::UnixStream::connect(server).await?;
    let (mut read, mut write) = stream.into_split();
    let (to, mut said) = mpsc::unbounded_channel::<FrontendMessage>();
    let (give, from) = mpsc::channel::<String>(WAITING);
    to.send(FrontendMessage::Hello(Hello {
        frontend: Frontend::Phone,
        version: VERSION,
        parts,
        last,
    }))?;
    tokio::spawn(async move {
        while let Some(message) = said.recv().await {
            if write
                .write_all(&proto::encode_core(&message))
                .await
                .is_err()
            {
                return;
            }
        }
    });
    tokio::spawn(async move {
        let mut buf = Vec::new();
        loop {
            match proto::take_core(&mut buf) {
                Ok(Some(message)) => {
                    let Ok(message) = String::from_utf8(message) else {
                        return;
                    };
                    if give.send(message).await.is_err() {
                        return;
                    }
                    continue;
                }
                Ok(None) => {}
                Err(_) => return,
            }
            tokio::select! {
                read = read.read_buf(&mut buf) => {
                    if matches!(read, Ok(0) | Err(_)) {
                        return;
                    }
                }
                () = give.closed() => return,
            }
        }
    });
    Ok(Connection { to, from })
}

/// `first` and the messages that come right after it, in order.
async fn together(first: String, from: &mut mpsc::Receiver<String>) -> Vec<String> {
    let mut messages = vec![first];
    while messages.len() < MOST_TOGETHER {
        match tokio::time::timeout(TOGETHER, from.recv()).await {
            Ok(Some(message)) => messages.push(message),
            // Ended, or nothing more for now.
            Ok(None) | Err(_) => break,
        }
    }
    messages
}

// ── The open apps ───────────────────────────────────────────────────────────

/// What an app says of itself as it opens its stream: the parts it follows,
/// and what it still holds of them.
#[derive(Debug, Deserialize)]
pub struct Opening {
    pub parts: Vec<Part>,
    pub last: Option<Last>,
}

struct Open {
    device: String,
    /// None until the server is reached.
    to: Option<mpsc::UnboundedSender<FrontendMessage>>,
}

/// The apps' open streams, by the name each request gives its own.
#[derive(Default)]
pub struct Streams(Mutex<HashMap<String, Open>>);

/// A stream's place among them, given up with it.
pub struct Place {
    streams: Arc<Streams>,
    pub name: String,
}

impl Drop for Place {
    fn drop(&mut self) {
        held(&self.streams.0).remove(&self.name);
    }
}

impl Streams {
    /// A place for `device`'s stream, under a name nobody could guess.
    pub fn open(self: &Arc<Streams>, device: &str) -> Option<Place> {
        let name: String = util::random_bytes(16)?
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        let open = Open {
            device: device.to_string(),
            to: None,
        };
        held(&self.0).insert(name.clone(), open);
        Some(Place {
            streams: self.clone(),
            name,
        })
    }

    /// Sends the server what `device` says on its stream.
    pub fn say(&self, name: &str, device: &str, message: FrontendMessage) -> Result<(), Unsaid> {
        // Pairing is `switchboard phone`'s to ask, for the device its own
        // code was shown on.
        let is_pairing =
            matches!(&message, FrontendMessage::Run(run) if run.action == names::PAIR_PHONE);
        let is_the_apps = matches!(
            message,
            FrontendMessage::Follow { .. }
                | FrontendMessage::Ask { .. }
                | FrontendMessage::Run(_)
                | FrontendMessage::Answer { .. }
        );
        if !is_the_apps || is_pairing {
            return Err(Unsaid::NotTheApps);
        }
        let streams = held(&self.0);
        let open = streams.get(name).filter(|open| open.device == device);
        let to = open.ok_or(Unsaid::NoStream)?.to.as_ref();
        let sent = to.is_some_and(|to| to.send(message).is_ok());
        if sent { Ok(()) } else { Err(Unsaid::Down) }
    }
}

impl Place {
    /// The server reached for it.
    pub fn connected(&self, to: mpsc::UnboundedSender<FrontendMessage>) {
        if let Some(open) = held(&self.streams.0).get_mut(&self.name) {
            open.to = Some(to);
        }
    }
}

/// Why what an app says isn't sent on.
#[derive(Debug, PartialEq)]
pub enum Unsaid {
    /// The server can't be reached.
    Down,
    /// Its stream has ended.
    NoStream,
    /// A message no app sends.
    NotTheApps,
}

/// An event of an app's stream.
#[derive(Default, Serialize)]
pub struct AppEvent {
    /// Its stream's name, said first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stream: Option<String>,
    /// The build serving the app, as it starts and as it changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub build: Option<String>,
    /// Whether a tab's screen is offered (Settings' phone_screen), as the
    /// build.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen: Option<bool>,
    /// Whether the server is reached, as that changes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live: Option<bool>,
}

impl AppEvent {
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}

/// An event of an app's stream with what the server says, in order, passed
/// on as it came.
pub fn said_event(messages: &[String]) -> String {
    format!("{{\"messages\":[{}]}}", messages.join(","))
}

/// What an app's stream carries beside what the server says, read again
/// every `build::LOOK`: the build serving it, and whether a tab's screen is
/// offered.
pub type Beside = (String, bool);

/// Fills an app's stream, an event each, until the app goes, the server
/// hangs up (the app then opens another with what it holds by now) or
/// `is_allowed` says no more, asked before every one.
pub async fn feed(
    server: PathBuf,
    place: Place,
    opening: Opening,
    out: mpsc::Sender<String>,
    beside: impl Fn() -> Beside + Clone + Send + 'static,
    is_allowed: impl Fn() -> bool + Clone + Send + 'static,
) {
    let look_beside = || {
        let read = tokio::task::spawn_blocking(beside.clone());
        async move { read.await.ok() }
    };
    let send = |event: String| {
        let (is_allowed, out) = (is_allowed.clone(), out.clone());
        async move {
            let allowed = tokio::task::spawn_blocking(is_allowed);
            allowed.await.unwrap_or(false) && out.send(event).await.is_ok()
        }
    };
    let Some(mut was) = look_beside().await else {
        return;
    };
    let first = AppEvent {
        stream: Some(place.name.clone()),
        build: Some(was.0.clone()),
        screen: Some(was.1),
        live: None,
    };
    if !send(first.text()).await {
        return;
    }
    let live = |live| AppEvent {
        live: Some(live),
        ..AppEvent::default()
    };
    let mut is_said_down = false;
    let mut connection = loop {
        match connect(&server, opening.parts.clone(), opening.last.clone()).await {
            Ok(connection) => break connection,
            Err(_) if is_said_down => {}
            Err(_) => {
                is_said_down = true;
                if !send(live(false).text()).await {
                    return;
                }
            }
        }
        tokio::select! {
            () = tokio::time::sleep(RETRY) => {}
            () = out.closed() => return,
        }
    };
    place.connected(connection.to.clone());
    let mut look = tokio::time::interval(super::build::LOOK);
    loop {
        let event = tokio::select! {
            message = connection.from.recv() => match message {
                Some(first) => said_event(&together(first, &mut connection.from).await),
                None => {
                    send(live(false).text()).await;
                    return;
                }
            },
            _ = look.tick() => {
                let Some(now) = look_beside().await else { return };
                if now == was {
                    continue;
                }
                was = now;
                AppEvent {
                    build: Some(was.0.clone()),
                    screen: Some(was.1),
                    ..AppEvent::default()
                }
                .text()
            }
            () = out.closed() => return,
        };
        if !send(event).await {
            return;
        }
    }
}

// ── The process's own ───────────────────────────────────────────────────────

/// What answers a request of the process's own.
#[derive(Debug)]
pub enum Answered {
    Reply(Reply),
    Outcome(Outcome),
}

/// The connection that stays, and what it follows.
pub struct Standing {
    server: PathBuf,
    /// None until the server is first heard from.
    tabs: watch::Sender<Option<Vec<Tab>>>,
    to: Mutex<Option<mpsc::UnboundedSender<FrontendMessage>>>,
    waiting: Mutex<HashMap<RequestId, oneshot::Sender<Answered>>>,
    asked: AtomicU64,
}

impl Standing {
    /// One to the server at a socket.
    pub fn new(server: PathBuf) -> Standing {
        Standing {
            server,
            tabs: watch::Sender::new(None),
            to: Mutex::new(None),
            waiting: Mutex::default(),
            asked: AtomicU64::new(1),
        }
    }

    /// Whether `pane` is one the server lists as a Claude tab's, no other
    /// being reached by its number alone: None while it hasn't been heard
    /// from.
    pub fn lists(&self, pane: u32) -> Option<bool> {
        let tabs = self.tabs.borrow();
        let mut panes = tabs.as_ref()?.iter().flat_map(|t| &t.panes);
        Some(panes.any(|p| p.0 == pane))
    }

    /// Asks the server something and waits for its answer, `None` when it
    /// can't be reached.
    pub async fn ask(
        &self,
        message: impl FnOnce(RequestId) -> FrontendMessage,
    ) -> Option<Answered> {
        let request = RequestId(self.asked.fetch_add(1, Ordering::Relaxed));
        let (tell, told) = oneshot::channel();
        held(&self.waiting).insert(request.clone(), tell);
        let message = message(request.clone());
        let sent = held(&self.to)
            .as_ref()
            .is_some_and(|to| to.send(message).is_ok());
        let answer = match sent {
            true => tokio::time::timeout(ANSWER_WAIT, told).await.ok(),
            false => None,
        };
        held(&self.waiting).remove(&request);
        answer?.ok()
    }

    /// Follows the tabs for as long as the process runs, telling `changed`
    /// what they were and are each time they change. What they were is kept
    /// while the server can't be reached, so what is asked of one then is
    /// said to be out of reach rather than gone.
    pub async fn follow(&self, changed: impl Fn(&[Tab], &[Tab])) {
        let mut before: Option<Vec<Tab>> = None;
        loop {
            let ended = self.follow_once(&mut before, &changed).await;
            // Whoever waits for an answer is told there is none.
            *held(&self.to) = None;
            held(&self.waiting).clear();
            if let Err(e) = ended {
                super::log::line(&format!("Switchboard's server: {e:#}"));
            }
            tokio::time::sleep(RETRY).await;
        }
    }

    async fn follow_once(
        &self,
        before: &mut Option<Vec<Tab>>,
        changed: &impl Fn(&[Tab], &[Tab]),
    ) -> Result<()> {
        let Connection { to, mut from } = connect(&self.server, vec![Part::Tabs], None).await?;
        *held(&self.to) = Some(to);
        let mut tabs: Option<Vec<Tab>> = None;
        while let Some(first) = from.recv().await {
            for message in together(first, &mut from).await {
                match serde_json::from_str(&message)? {
                    ServerMessage::Version { version } => {
                        bail!("it speaks version {version} of the protocol, and this {VERSION}")
                    }
                    ServerMessage::Reply { request, reply } => {
                        self.answered(&request, Answered::Reply(reply));
                    }
                    ServerMessage::Outcome { request, outcome } => {
                        self.answered(&request, Answered::Outcome(outcome));
                    }
                    ServerMessage::State { parts, .. } => {
                        for part in parts {
                            take_whole(&mut tabs, part);
                        }
                    }
                    ServerMessage::Changed { to, .. } => take(&mut tabs, *to),
                    _ => {}
                }
            }
            let Some(now) = &tabs else { continue };
            if before.as_ref() == Some(now) {
                self.tabs.send_replace(Some(now.clone()));
                continue;
            }
            if let Some(before) = before.as_ref() {
                changed(before, now);
            }
            self.tabs.send_replace(Some(now.clone()));
            *before = Some(now.clone());
        }
        Err(anyhow!("it hung up"))
    }

    fn answered(&self, request: &RequestId, answer: Answered) {
        if let Some(tell) = held(&self.waiting).remove(request) {
            let _ = tell.send(answer);
        }
    }
}

fn take_whole(tabs: &mut Option<Vec<Tab>>, part: Holds) {
    if let Holds::Tabs { tabs: now, .. } = part {
        *tabs = Some(now);
    }
}

fn take(tabs: &mut Option<Vec<Tab>>, change: Change) {
    match change {
        Change::Whole { part } => take_whole(tabs, part),
        Change::Tab { tab } => {
            let tabs = tabs.get_or_insert_default();
            match tabs.iter_mut().find(|t| t.id == tab.id) {
                Some(was) => *was = tab,
                None => tabs.push(tab),
            }
        }
        Change::TabGone { tab } => {
            if let Some(tabs) = tabs {
                tabs.retain(|t| t.id != tab);
            }
        }
        _ => {}
    }
}

// ── The screen's two commands ───────────────────────────────────────────────

/// Why the server didn't do what it was asked: it refused, in its words,
/// or it couldn't be reached, or went without answering.
#[derive(Debug, PartialEq)]
pub enum Refused {
    No(String),
    Down,
}

/// Asks the server one of the commands the screen view goes by
/// (`claude-screen`, `claude-keys`), which refuse a pane not running
/// Claude: what it printed. The screen is drawn at the pane's own size with
/// its colors, and its keys go by name, which no action of the protocol
/// does for a phone.
pub fn command(server: &Path, args: &[String]) -> Result<String, Refused> {
    use crate::mux::proto::ClientMsg;
    let asked = ClientMsg::Command {
        args: args.to_vec(),
        cwd: std::env::current_dir().unwrap_or_else(|_| "/".into()),
        pane: None,
        stdin: None,
        by_hand: false,
    };
    let mut stream = std::os::unix::net::UnixStream::connect(server).map_err(|_| Refused::Down)?;
    // A server that takes the ask and never answers holds no thread for good.
    let _ = stream.set_read_timeout(Some(ANSWER_WAIT));
    // One that hung up partway may have done it, so that is no refusal.
    let answer = socket::exchange(&mut stream, &asked).map_err(|_| Refused::Down)?;
    let said = |bytes: &[u8]| String::from_utf8_lossy(bytes).trim_end().to_string();
    match answer {
        (0, out, _) => Ok(said(&out)),
        (_, _, err) => Err(Refused::No(said(&err).trim().to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use switchboard_protocol::frontend::Wanted;

    fn asked() -> FrontendMessage {
        FrontendMessage::Ask {
            request: RequestId(1),
            wanted: Wanted::Offers {
                on: switchboard_protocol::action::Target::Nothing,
            },
        }
    }

    #[test]
    fn only_the_phone_a_stream_is_open_on_speaks_on_it() {
        let streams = Arc::new(Streams::default());
        let place = streams.open("phone").unwrap();
        let name = place.name.clone();
        assert_eq!(streams.say(&name, "phone", asked()), Err(Unsaid::Down));
        let (to, mut said) = mpsc::unbounded_channel();
        place.connected(to);
        assert_eq!(streams.say(&name, "phone", asked()), Ok(()));
        assert_eq!(said.try_recv().ok(), Some(asked()));
        assert_eq!(streams.say(&name, "tablet", asked()), Err(Unsaid::NoStream));
        drop(place);
        assert_eq!(streams.say(&name, "phone", asked()), Err(Unsaid::NoStream));
    }

    #[test]
    fn an_app_neither_greets_nor_uploads_on_its_stream() {
        let streams = Arc::new(Streams::default());
        let place = streams.open("phone").unwrap();
        let (to, _said) = mpsc::unbounded_channel();
        place.connected(to);
        let picture = FrontendMessage::Picture {
            request: RequestId(1),
            name: "a.png".into(),
            data: String::new(),
        };
        let refused = Err(Unsaid::NotTheApps);
        assert_eq!(streams.say(&place.name, "phone", picture), refused);
        let hello = FrontendMessage::Hello(Hello {
            frontend: Frontend::Mac,
            version: VERSION,
            parts: Vec::new(),
            last: None,
        });
        assert_eq!(streams.say(&place.name, "phone", hello), refused);
    }

    #[test]
    fn a_command_the_server_goes_without_answering_is_no_refusal() {
        let tmp = crate::mux::socket::testing::TempDir::new();
        let path = tmp.path().join("s");
        let args = ["claude-keys".to_string()];
        assert_eq!(command(&path, &args), Err(Refused::Down));
        let listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            use std::io::Read;
            let (mut stream, _) = listener.accept().unwrap();
            let _ = stream.read(&mut [0; 1024]);
        });
        assert_eq!(command(&path, &args), Err(Refused::Down));
        server.join().unwrap();
    }

    #[tokio::test]
    async fn what_comes_together_goes_as_one_event() {
        let (give, mut from) = mpsc::channel(8);
        for message in [r#"{"type":"a"}"#, r#"{"type":"b"}"#] {
            give.send(message.to_string()).await.unwrap();
        }
        let first = from.recv().await.unwrap();
        let event = said_event(&together(first, &mut from).await);
        assert_eq!(event, r#"{"messages":[{"type":"a"},{"type":"b"}]}"#);
    }
}

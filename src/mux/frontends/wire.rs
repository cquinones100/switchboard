//! A frontend's connection: the protocol's messages as frames of the
//! socket's own shape (src/mux/proto.rs) with a tag of their own
//! (`switchboard_protocol::TAG`), the first the protocol's `Hello`, told
//! from every other first message on the socket by that tag.
//!
//! A `Hello` of another version is answered with the server's and the
//! connection ended, its version read before the rest, which may not read
//! at all. Anything else that doesn't read as a message ends the connection,
//! since both sides speak the same version.
//!
//! The connection reads into a buffer of its own and writes from one, so it
//! can stop between two frames and be handed to a new build with the frame
//! read or written half (`Hold`), as an attached terminal's is.

use std::collections::VecDeque;
use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use switchboard_protocol::{FrontendMessage, ServerMessage, Speaks, VERSION};
use tokio::net::UnixStream;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout_at};

use super::{ConnectionId, Frontends, FrontendsEvent, Sender};
use crate::mux::proto;
use crate::mux::server::{Event, Held, Hold};

/// The first byte of a frontend's connection.
pub const FIRST: u8 = switchboard_protocol::TAG;

/// How long what is queued has to be written as the connection is handed
/// over or ended; the rest goes to the new build to write.
const FLUSH: Duration = Duration::from_millis(500);

/// Output held for a frontend that isn't reading before the messages wait in
/// the channel instead, where `Sender` counts them.
const OUTPUT_HELD: usize = 1 << 20;

static NEXT: AtomicU64 = AtomicU64::new(1);

/// A connection's bytes: the stream, what is read of a frame not yet whole,
/// and what is still to be written.
struct Wire {
    stream: UnixStream,
    input: Vec<u8>,
    output: VecDeque<u8>,
}

impl Wire {
    /// Reads what there is: `false` once the peer has gone.
    fn read(&mut self) -> bool {
        let mut buf = [0u8; 16 * 1024];
        match self.stream.try_read(&mut buf) {
            Ok(0) => false,
            Ok(n) => {
                self.input.extend_from_slice(&buf[..n]);
                true
            }
            Err(e) => e.kind() == io::ErrorKind::WouldBlock,
        }
    }

    /// Writes what it takes now: `false` once the peer has gone.
    fn write(&mut self) -> bool {
        match self.stream.try_write(self.output.as_slices().0) {
            Ok(n) => {
                self.output.drain(..n);
                true
            }
            Err(e) => e.kind() == io::ErrorKind::WouldBlock,
        }
    }

    /// Writes what is held, for `FLUSH` at most: `false` once the peer has
    /// gone.
    async fn flush(&mut self) -> bool {
        let until = Instant::now() + FLUSH;
        while !self.output.is_empty() {
            match timeout_at(until, self.stream.writable()).await {
                Ok(Ok(())) if self.write() => {}
                Err(_) => return true,
                Ok(_) => return false,
            }
        }
        true
    }

    fn say(&mut self, message: &ServerMessage) {
        self.output.extend(proto::encode_core(message));
    }
}

/// Serves a frontend whose first byte, `FIRST`, is already read, until
/// either side ends the connection.
pub async fn serve(stream: UnixStream, tx: mpsc::UnboundedSender<Event>) {
    let mut wire = Wire {
        stream,
        input: vec![FIRST],
        output: VecDeque::new(),
    };
    let first = loop {
        match proto::take_core(&mut wire.input) {
            Ok(Some(first)) => break first,
            Ok(None) => {}
            Err(e) => {
                eprintln!("switchboard server: a frontend's first message: {e}");
                return;
            }
        }
        if wire.stream.readable().await.is_err() || !wire.read() {
            return;
        }
    };
    let hello = match greet(&first) {
        Greeting::Hello(hello) => hello,
        Greeting::OtherVersion => {
            wire.say(&ServerMessage::Version { version: VERSION });
            wire.flush().await;
            return;
        }
        Greeting::Unread(why) => {
            eprintln!("switchboard server: a frontend's first message: {why}");
            return;
        }
    };
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (to, messages, holds) = Sender::new();
    let waiting = to.waiting.clone();
    let arrived = FrontendsEvent::Arrived { id, hello, to };
    if tx.send(Event::to::<Frontends>(arrived)).is_ok() {
        carry(wire, id, tx, messages, holds, waiting).await;
    }
}

/// Serves a connection given back or handed over again, its bytes as they
/// were.
pub(super) fn serve_again(
    held: Held,
    id: ConnectionId,
    tx: mpsc::UnboundedSender<Event>,
) -> io::Result<Sender> {
    held.stream.set_nonblocking(true)?;
    let wire = Wire {
        stream: UnixStream::from_std(held.stream)?,
        input: held.input,
        output: held.output.into(),
    };
    NEXT.fetch_max(id + 1, Ordering::Relaxed);
    let (to, messages, holds) = Sender::new();
    let waiting = to.waiting.clone();
    tokio::spawn(carry(wire, id, tx, messages, holds, waiting));
    Ok(to)
}

/// Carries the messages both ways until either side ends the connection, or
/// it is given back. The server ends it by letting go of its `Sender`: what
/// was sent is written first.
async fn carry(
    mut wire: Wire,
    id: ConnectionId,
    tx: mpsc::UnboundedSender<Event>,
    mut messages: mpsc::UnboundedReceiver<ServerMessage>,
    mut holds: mpsc::UnboundedReceiver<Hold>,
    waiting: Arc<AtomicUsize>,
) {
    let tell = |event: FrontendsEvent| tx.send(Event::to::<Frontends>(event)).is_ok();
    let written = |wire: &mut Wire, message: ServerMessage| {
        waiting.fetch_sub(1, Ordering::Relaxed);
        wire.say(&message);
    };
    let mut reading = true;
    loop {
        if reading && !take(&mut wire.input, |m| tell(FrontendsEvent::Said(id, m))) {
            break;
        }
        tokio::select! {
            biased;
            asked = holds.recv() => match asked {
                Some(Hold::Pause) => reading = false,
                Some(Hold::Resume) => reading = true,
                Some(Hold::Give(back)) => {
                    while let Ok(message) = messages.try_recv() {
                        written(&mut wire, message);
                    }
                    let is_there = wire.flush().await;
                    let stream = is_there.then(|| wire.stream.into_std().ok()).flatten();
                    let _ = back.send(stream.map(|stream| Held {
                        stream,
                        input: wire.input,
                        output: wire.output.into(),
                    }));
                    return;
                }
                // The server let go of it.
                None => {
                    while let Ok(message) = messages.try_recv() {
                        written(&mut wire, message);
                    }
                    wire.flush().await;
                    return;
                }
            },
            message = messages.recv(), if wire.output.len() < OUTPUT_HELD => {
                if let Some(message) = message {
                    written(&mut wire, message);
                }
            }
            ready = wire.stream.writable(), if !wire.output.is_empty() => {
                if ready.is_err() || !wire.write() {
                    break;
                }
            }
            ready = wire.stream.readable(), if reading => {
                if ready.is_err() || !wire.read() {
                    break;
                }
            }
        }
    }
    tell(FrontendsEvent::Gone(id));
}

/// Takes the whole messages off what was read: `false` at one that doesn't
/// read, or that nobody takes.
fn take(input: &mut Vec<u8>, tell: impl Fn(FrontendMessage) -> bool) -> bool {
    loop {
        let read = match proto::take_core(input) {
            Ok(Some(payload)) => serde_json::from_slice(&payload).map_err(io::Error::from),
            Ok(None) => return true,
            Err(e) => Err(e),
        };
        match read {
            Ok(message) => {
                if !tell(message) {
                    return false;
                }
            }
            Err(e) => {
                eprintln!("switchboard server: a frontend's message: {e}");
                return false;
            }
        }
    }
}

enum Greeting {
    Hello(switchboard_protocol::frontend::Hello),
    OtherVersion,
    Unread(String),
}

fn greet(payload: &[u8]) -> Greeting {
    let unread = |why: &dyn std::fmt::Display| Greeting::Unread(why.to_string());
    let said: serde_json::Value = match serde_json::from_slice(payload) {
        Ok(said) => said,
        Err(e) => return unread(&e),
    };
    if said["type"] != "hello" {
        return unread(&"it isn't a hello");
    }
    match serde_json::from_value::<Speaks>(said.clone()) {
        Ok(speaks) if speaks.version != VERSION => return Greeting::OtherVersion,
        Ok(_) => {}
        Err(e) => return unread(&e),
    }
    match serde_json::from_value(said) {
        Ok(FrontendMessage::Hello(hello)) => Greeting::Hello(hello),
        Ok(_) => unread(&"it isn't a hello"),
        Err(e) => unread(&e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_hello_of_another_version_is_known_though_the_rest_of_it_does_not_read() {
        let other = format!(r#"{{"type":"hello","version":{},"color":1}}"#, VERSION + 1);
        assert!(matches!(greet(other.as_bytes()), Greeting::OtherVersion));
        let same = format!(
            r#"{{"type":"hello","frontend":"mac","version":{VERSION},"parts":[],"last":null}}"#
        );
        assert!(matches!(greet(same.as_bytes()), Greeting::Hello(_)));
        for not_one in [r#"{"type":"run"}"#, r#"{"type":"hello"}"#, "{"] {
            assert!(matches!(greet(not_one.as_bytes()), Greeting::Unread(_)));
        }
    }
}

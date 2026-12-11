//! M-p with the diff in front: this program's side of it. The diff in a
//! pane listens, as the PR view does, on its pane's socket
//! (`views::follow::socket_for`, `view-<pane>.sock`), taking the same two
//! lines a connection: `palette`, answered with what the diff offers where
//! it is now in the JSON Notes answers with (`notes::socket::InFront`),
//! and `run <words>`, one of those run in the diff as its key or menu
//! entry would.
//!
//! The diff never reaches a socket itself: it asks its host, through the
//! plugin API, what M-p wants (`ask::Workspace::Wanted`) on each turn of
//! its loop, never waiting, and answers a `palette` with
//! `ask::Workspace::Offers`, which the connection waits for (`WAIT`) as
//! Notes' socket waits on the app. The socket is opened on the first ask
//! and removed as the diff ends (`close`).

use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use switchboard_plugin_api::{Offered, Wanted};

/// How long a connection waits on the diff's answer.
const WAIT: Duration = Duration::from_secs(2);

/// What a connection asked, and where a `palette`'s answer goes.
type Asked = (Wanted, Option<Sender<String>>);

/// The diff's socket while it listens: what was asked, and the answer a
/// `palette` waits for.
struct Listening {
    asked: Mutex<Receiver<Asked>>,
    waiting: Mutex<Vec<Sender<String>>>,
    socket: Removed,
}

/// The socket's file.
struct Removed(PathBuf);

static LISTENING: OnceLock<Option<Listening>> = OnceLock::new();

/// The socket taken away as the diff ends, since a static is never
/// dropped: `switchboard diff` calls it once its run returns.
pub fn close() {
    if let Some(Some(listening)) = LISTENING.get() {
        let _ = std::fs::remove_file(&listening.socket.0);
    }
}

/// What M-p wants of the diff since it last asked: the socket opened on
/// the first ask, in a pane of the workspace; nothing outside one.
pub fn wanted() -> Option<Wanted> {
    let listening = LISTENING
        .get_or_init(|| {
            let pane = std::env::var("SWITCHBOARD_PANE")
                .ok()
                .filter(|p| p.starts_with('%'))?;
            listen(&crate::views::follow::socket_for(&pane))
        })
        .as_ref()?;
    let (wanted, answer) = listening
        .asked
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .try_recv()
        .ok()?;
    if let Some(answer) = answer {
        listening
            .waiting
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(answer);
    }
    Some(wanted)
}

/// What the diff offers where it is now, for each `palette` waiting.
/// Whether anyone was told.
pub fn offers(commands: Vec<Offered>) -> bool {
    let Some(Some(listening)) = LISTENING.get() else {
        return false;
    };
    let reply = reply(&commands);
    let waiting = std::mem::take(&mut *listening.waiting.lock().unwrap_or_else(|p| p.into_inner()));
    let told = !waiting.is_empty();
    for answer in waiting {
        let _ = answer.send(reply.clone());
    }
    told
}

/// `palette`'s answer, after its `ok `: each command by its words, its key
/// in the diff and its tag.
fn reply(commands: &[Offered]) -> String {
    crate::notes::socket::InFront {
        note: None,
        commands: commands
            .iter()
            .filter(|c| !c.words.is_empty() && !c.words.contains('\n'))
            .map(|c| crate::notes::socket::Listed {
                name: c.words.clone(),
                key: c.key.clone(),
                tag: c.tag.clone(),
            })
            .collect(),
    }
    .reply()
}

/// What a line on the socket asks.
fn request(line: &str) -> Option<Wanted> {
    let line = line.trim_end_matches(['\n', '\r']);
    if line == crate::views::follow::PALETTE {
        return Some(Wanted::Palette);
    }
    let words = line.strip_prefix(crate::views::follow::RUN)?;
    (!words.is_empty()).then(|| Wanted::Run {
        words: words.to_string(),
    })
}

fn listen(at: &Path) -> Option<Listening> {
    let _ = std::fs::remove_file(at);
    if let Some(dir) = at.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let listener = UnixListener::bind(at).ok()?;
    let (tx, asked) = channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(stream) = stream else { continue };
            let tx = tx.clone();
            std::thread::spawn(move || serve(stream, &tx));
        }
    });
    Some(Listening {
        asked: Mutex::new(asked),
        waiting: Mutex::default(),
        socket: Removed(at.to_path_buf()),
    })
}

fn serve(stream: UnixStream, asks: &Sender<Asked>) {
    let _ = stream.set_read_timeout(Some(WAIT));
    let _ = stream.set_write_timeout(Some(WAIT));
    let mut line = String::new();
    let Ok(reader) = stream.try_clone() else {
        return;
    };
    if BufReader::new(reader).read_line(&mut line).is_err() {
        return;
    }
    let reply = match request(&line) {
        None => "error not a request".to_string(),
        Some(Wanted::Palette) => {
            let (answer, answered) = channel();
            if asks.send((Wanted::Palette, Some(answer))).is_err() {
                return;
            }
            match answered.recv_timeout(WAIT) {
                Ok(json) => format!("ok {json}"),
                Err(_) => "error the diff didn't answer".to_string(),
            }
        }
        Some(run) => {
            if asks.send((run, None)).is_err() {
                return;
            }
            "ok".to_string()
        }
    };
    let mut stream = stream;
    let _ = stream.write_all(format!("{reply}\n").as_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_asks_for_the_offers_or_a_run() {
        assert_eq!(request("palette\n"), Some(Wanted::Palette));
        assert_eq!(
            request("run Story view"),
            Some(Wanted::Run {
                words: "Story view".into()
            })
        );
        for not_one in ["run ", "reread", "rm -rf"] {
            assert_eq!(request(not_one), None, "{not_one:?}");
        }
    }

    #[test]
    fn the_offers_read_back_as_the_palette_reads_them() {
        let offered = [Offered {
            words: "Story view".into(),
            key: "{ }".into(),
            tag: "views".into(),
        }];
        let front = crate::notes::socket::InFront::read(&reply(&offered)).unwrap();
        assert_eq!(front.commands[0].name, "Story view");
        assert_eq!(front.commands[0].key, "{ }");
        assert_eq!(front.commands[0].tag, "views");
    }
}

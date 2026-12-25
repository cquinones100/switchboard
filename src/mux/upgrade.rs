//! Restarting the server on a new build without ending anything in it:
//! `switchboard upgrade`. A new build only takes effect once the server
//! starts again, which used to end every pane's program (a Claude session
//! mid-turn, a build, a shell). Here the server replaces itself with the
//! binary at the path it was started from (`execv`, so its pid stays the
//! same), handing the new build every pane's terminal: the master's
//! descriptor is kept open across the exec, so the panes' programs, still
//! the process's children, never see their terminal close, get no SIGHUP,
//! and go on untouched. The new build takes each one up (`Pane::adopt`)
//! rather than starting anything, draws what it showed again
//! (src/mux/replay.rs), and tells its program its size again, so a
//! full-screen program draws itself again.
//!
//! What goes across is a file in the state directory (`handover.json`,
//! readable only by you, removed once read) in the saved layout's shape
//! (src/mux/persist.rs), with what a handover needs beside it: each pane's
//! descriptor, program, size, screen and the input still to be written to
//! it; the listening socket and the server's lock, by descriptor, so no
//! connection is refused and no other server starts in between; what each
//! pane's Claude was doing; the pictures each pane's program gave the
//! terminal, which a program gives once and the new build may have to
//! draw as sixel (src/mux/sixel), by their file's path or, for those given
//! inline, their data, up to 64 MB of it, the newest first; and the
//! connection of the `switchboard upgrade` that asked, which the new build
//! answers.
//!
//! Attached terminals stay attached without noticing: each connection is
//! handed over by descriptor too, with its session and size. A connection
//! first stops reading (what the terminal sends meanwhile waits in the
//! socket for the new build), then, once the panes are paused and the last
//! frame drawn, writes what is queued for it and gives back the frame it
//! had half read and whatever it couldn't write in time, which the new
//! build reads and writes first; so the stream of frames never breaks,
//! and a client from before this feature, which knows nothing of it, goes
//! on as it was. The new build draws each screen again whole.
//!
//! Safety first, since a build that can't take the panes up loses them all:
//! before anything stops, the new binary is asked `server
//! --handover-version`, and only one that answers the version this server
//! writes is exec'd (a build from before this feature doesn't know the
//! flag). The panes are then paused (src/mux/pty.rs) and the commands under
//! way answered, so nothing read is lost and nothing half-written; should
//! anything fail before the exec, or the exec itself, every descriptor is
//! closed on exec again, the panes resume, the socket listens again, and
//! the server goes on as it was, saying why. The new build keeps whatever
//! it can take up, says in its log and to whoever asked what it couldn't,
//! and never ends a program it took up.

use crate::settings::Key;
use std::ffi::CString;
use std::io::{self, Write as _};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::sync::oneshot;

use super::build_row::{Build, Shown, Steps};
use super::pane::{HandedPane, Pane, PaneAdopt};
use super::part::CtxExt as _;
use super::persist::Saved;
use super::proto::{self, ServerMsg};
use super::server::{Answer, ClientId, Event, Held, Hold, Loop, PaneSlot, Reply, Server};
use super::{PaneId, pty};
use crate::agent::PaneAgent;
use crate::ui::message::ListRow;
use crate::ui::windows::Window;
use crate::{paths, settings};

/// The handover file's shape, which `server --handover-version` prints: a
/// build is exec'd only when it prints the one this build writes.
pub const VERSION: u32 = 1;
/// The file, in the state directory.
pub const FILE: &str = "handover.json";
/// How long the new binary has to say its version: the first run of a
/// file just written can take seconds (a security agent looking at it, or
/// a busy disk paging it in), so this only stops a build that hangs.
const CHECK_WAIT: Duration = Duration::from_secs(30);
/// How long the panes have to pause and the commands under way to be
/// answered before the handover goes ahead without them.
const SETTLE: Duration = Duration::from_secs(1);
/// How long the connection that asked has to be handed back.
const ASKER_WAIT: Duration = Duration::from_secs(1);

/// The binary the server was started from, as its path was then: on Linux
/// the running binary's own name points at a deleted file once a new one
/// is put in its place, so it is read as the server starts.
static STARTED_FROM: OnceLock<PathBuf> = OnceLock::new();

/// Notes which binary the server was started from, for an upgrade later.
pub fn remember_binary() {
    if let Ok(path) = crate::util::exe() {
        super::latest::remember(&path);
        let _ = STARTED_FROM.set(path);
    }
}

/// The path the server was started from, which an upgrade execs as it is
/// on disk now.
pub fn binary() -> Option<PathBuf> {
    STARTED_FROM.get().cloned()
}

/// What one server hands the build it replaces itself with.
#[derive(Debug, Serialize, Deserialize)]
pub struct Handover {
    pub version: u32,
    /// The build handing over, as `switchboard --version` names it.
    #[serde(default)]
    pub from: String,
    /// The commit the build handing over was made from, so the new one
    /// can list the commits between them; empty from a build before it.
    #[serde(default)]
    pub from_commit: String,
    /// What M-p's build adds to the message after the restart (whether it
    /// built, a fetch that failed), else empty.
    #[serde(default)]
    pub note: String,
    /// The message after the restart is said on the screen as well as to
    /// the asker: `upgrade --latest`'s command may have gone (a Bash call
    /// timed out during the build), which its connection can't tell.
    #[serde(default)]
    pub say_too: bool,
    /// The listening socket's descriptor.
    pub listener: RawFd,
    /// The server lock's descriptor.
    #[serde(default)]
    pub lock: Option<RawFd>,
    /// Every session and tab, and every pane's options, as persist saves
    /// them (`persist::layout_now`).
    pub layout: Saved,
    #[serde(default)]
    pub panes: Vec<HandedPane>,
    /// The connection of the `switchboard upgrade` that asked, answered by
    /// the new build.
    #[serde(default)]
    pub asker: Option<RawFd>,
    /// The terminal whose key asked, told once it is done.
    #[serde(default)]
    pub client: Option<u32>,
    /// A cell's size in pixels, as the terminal attached last said.
    #[serde(default)]
    pub cell: Option<(u16, u16)>,
    /// What each pane's Claude was doing.
    #[serde(default)]
    pub agents: Vec<(PaneId, PaneAgent)>,
    /// The directory each pane's Claude last said it works in, with the
    /// process group in front when it said so (`Agents::said_dirs`): an idle
    /// Claude sends no hook that would say it again.
    #[serde(default)]
    pub agent_dirs: Vec<(PaneId, u32, PathBuf)>,
    /// The terminals attached.
    #[serde(default)]
    pub clients: Vec<HandedClient>,
    /// The next pane's and tab's numbers, so one closed before isn't given
    /// again.
    #[serde(default)]
    pub next_pane: u32,
    #[serde(default)]
    pub next_tab: u32,
    /// The pictures each pane's program gave the terminal (src/mux/sixel),
    /// given once, which the new build draws as sixel: by a file's path, or
    /// their data when given inline.
    #[serde(default)]
    pub images: Vec<(PaneId, Vec<crate::mux::sixel::kitty::Handed>)>,
    /// A cell's size in pixels as the terminal answered when asked.
    #[serde(default)]
    pub asked_cell: Option<(u16, u16)>,
    /// The links in what you sent each pane's Claude (src/views/given.rs),
    /// as a build that kept no times handed them over; read when
    /// `given_links` is missing, and still written for such a build.
    #[serde(default)]
    pub given: Vec<(PaneId, Vec<String>)>,
    /// The links in what you sent each pane's Claude and in what it
    /// answered, each with when it was last seen (src/views/given.rs).
    #[serde(default)]
    pub given_links: Vec<(PaneId, Vec<crate::views::given::Kept>)>,
    /// The computer held awake by hand, until you say (src/awake).
    #[serde(default)]
    pub awake_by_hand: bool,
    /// Who holds and waits for the queue's slots (src/slots), whose
    /// commands go on running.
    #[serde(default)]
    pub slots: crate::slots::Board,
    /// How many panes the layout last saved held, so a layout that lost
    /// panes before the upgrade still holds `persist::SHRINK_HOLD` before
    /// it is written (src/mux/persist.rs); none from an older build.
    #[serde(default)]
    pub written_panes: Option<usize>,
    /// The coordinator's pane, which no tab holds (src/coordinator), so
    /// it isn't given a tab of its own as a pane left without one is.
    #[serde(default)]
    pub coordinator: Option<PaneId>,
    /// The events still waiting to be typed into it and the tab it opened
    /// last.
    #[cfg(feature = "coordinator")]
    #[serde(default)]
    pub coordinator_state: crate::coordinator::Handed,
    /// Each Claude pane's session and the sessions it had before, for
    /// its history (src/history), with no screen.
    #[serde(default)]
    pub history: Vec<(PaneId, crate::history::Handed)>,
    /// The pictures each Claude pane's Claude showed with `look`, for
    /// its channel on the phone (src/remote/looks.rs).
    #[serde(default)]
    pub phone_looks: Vec<(PaneId, Vec<crate::remote::looks::Kept>)>,
    /// The clients, terminals, whose window is without the keys
    /// (src/mux/native/notices.rs).
    #[serde(default)]
    pub behind: Vec<u32>,
    /// The frontends that speak the core protocol (src/mux/frontends).
    #[serde(default)]
    pub frontends: super::frontends::Handed,
    /// The invitations answered that the calendar's feed may still give as
    /// they were (src/day/calendar.rs).
    #[serde(default)]
    pub invitations: crate::day::calendar::Answers,
}

impl Handover {
    /// Every descriptor handed over, kept open across the exec.
    pub fn fds(&self) -> Vec<RawFd> {
        let mut fds = vec![self.listener];
        fds.extend(self.lock);
        fds.extend(self.asker);
        fds.extend(self.panes.iter().map(|p| p.fd));
        fds.extend(self.clients.iter().map(|c| c.fd));
        fds.extend(self.frontends.fds());
        fds
    }
}

/// Reads the handover and closes every descriptor the build before left
/// open but didn't hand over, before this build opens any of its own: a
/// build from before `pty::close_on_exec_all_but` carried over whatever a
/// library opened without close-on-exec, which nothing here knows or
/// closes.
pub fn take_up(file: &Path) -> Result<Handover> {
    let handover = read_file(file)?;
    pty::close_all_but(&handover.fds());
    Ok(handover)
}

/// An attached terminal handed over: its connection by descriptor, where it
/// was in the stream of frames, and what it was showing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct HandedClient {
    pub id: u32,
    pub fd: RawFd,
    pub session: String,
    pub cols: u16,
    pub rows: u16,
    /// What its terminal says it is, for whether it draws images; none
    /// from a build before it was kept (text, then, until it attaches
    /// again).
    #[serde(default)]
    pub term: String,
    /// How long since it was last used, so the one used last still sizes
    /// its session.
    #[serde(default)]
    pub idle_ms: u64,
    /// Bytes read of a frame not yet whole.
    #[serde(default)]
    pub input: Vec<u8>,
    /// Bytes of frames not yet written.
    #[serde(default)]
    pub output: Vec<u8>,
    /// The cell its mouse was last reported at, so the pointer's shape is
    /// sent again for what is under it once the new build draws.
    #[serde(default)]
    pub mouse_at: Option<(u16, u16)>,
    /// Its window, which it says again only as that changes.
    #[serde(default)]
    pub window: super::terminal::Window,
    /// A native client, and the pictures it holds (src/mux/native); none
    /// for a terminal.
    #[serde(default)]
    pub native: Option<super::native::Handed>,
}

/// Writes the handover, readable only by you, in place of any left before.
pub fn write_file(file: &Path, handover: &Handover) -> io::Result<()> {
    let json = serde_json::to_vec(handover).map_err(io::Error::other)?;
    match std::fs::remove_file(file) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let mut out = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(file)?;
    out.write_all(&json)?;
    out.sync_all()
}

/// Reads a handover and removes its file, refusing one of another version.
pub fn read_file(file: &Path) -> Result<Handover> {
    // Removed once read, and kept when it can't be (out of descriptors,
    // say), so what it holds isn't lost with it.
    let text = std::fs::read(file).with_context(|| format!("reading {}", file.display()))?;
    let _ = std::fs::remove_file(file);
    let handover: Handover =
        serde_json::from_slice(&text).with_context(|| format!("reading {}", file.display()))?;
    if handover.version != VERSION {
        bail!(
            "it is version {}, and this build reads {VERSION}",
            handover.version
        );
    }
    Ok(handover)
}

/// Whether `binary` takes a handover this build writes: it must answer
/// `server --handover-version` with `VERSION` within `CHECK_WAIT`. Gives
/// why not, in words.
pub fn check(binary: &Path) -> Result<(), String> {
    let mut child = Command::new(binary)
        .args(["server", "--handover-version"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{} couldn't be run ({e})", paths::tilde(binary)))?;
    let deadline = Instant::now() + CHECK_WAIT;
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(10)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!(
                    "{} didn't say whether it can take over",
                    paths::tilde(binary)
                ));
            }
        }
    };
    let mut out = String::new();
    if let Some(mut stdout) = child.stdout.take() {
        let _ = io::Read::read_to_string(&mut stdout, &mut out);
    }
    match out.trim().parse::<u32>() {
        Ok(v) if status.success() && v == VERSION => Ok(()),
        Ok(v) if status.success() => Err(format!(
            "{} takes over in format {v}, and this server hands over in {VERSION}",
            paths::tilde(binary)
        )),
        _ => Err(format!(
            "{} can't take over from a running server (a build from before upgrades)",
            paths::tilde(binary)
        )),
    }
}

/// Replaces this process with `binary`, as `switchboard server --handover
/// <file>`; returns only if that fails, with why.
fn exec(binary: &Path, file: &Path) -> io::Error {
    use std::os::unix::ffi::OsStrExt;
    let cstr =
        |bytes: &[u8]| CString::new(bytes).map_err(|_| io::Error::other("a path with a NUL"));
    let path = match cstr(binary.as_os_str().as_bytes()) {
        Ok(p) => p,
        Err(e) => return e,
    };
    let file = match cstr(file.as_os_str().as_bytes()) {
        Ok(f) => f,
        Err(e) => return e,
    };
    // Named `switchboard`, whatever the file is called, so it runs the
    // server rather than a command a link's name would choose.
    let args = [
        c"switchboard".to_owned(),
        c"server".to_owned(),
        c"--handover".to_owned(),
        file,
    ];
    let mut argv: Vec<*const libc::c_char> = args.iter().map(|a| a.as_ptr()).collect();
    argv.push(std::ptr::null());
    // SAFETY: signals blocked in this thread would stay blocked in the new
    // program, so none are; execv reads the NUL-terminated strings and the
    // NULL-terminated list, which outlive the call.
    unsafe {
        let mut none: libc::sigset_t = std::mem::zeroed();
        libc::sigemptyset(&mut none);
        libc::pthread_sigmask(libc::SIG_SETMASK, &none, std::ptr::null_mut());
        libc::execv(path.as_ptr(), argv.as_ptr());
    }
    io::Error::last_os_error()
}

// ── The old server's side ───────────────────────────────────────────────────

/// What the server keeps of an upgrade under way.
#[derive(Default)]
pub struct Upgrade {
    pending: Option<Pending>,
    /// The handover has begun: another upgrade asked meanwhile is refused.
    handing: bool,
    /// M-p's restart is building first (src/mux/latest.rs).
    building: bool,
    /// The `switchboard upgrade --latest` waiting on that build, answered
    /// as it ends: by the new build once it has taken over, else here.
    latest_asker: Option<oneshot::Sender<Answer>>,
    /// What the build row shows (src/mux/build_row.rs): the build under
    /// way, how it failed, or the restart just made.
    pub shown: Option<Shown>,
    /// Cargo's error lines, told as the build failed, kept for its row.
    failed: Vec<String>,
    /// The build's own spinner frame, turned by its timer (`Tick`) while
    /// it builds, for the sidebar's row and the steps box, which nothing
    /// else redraws.
    pub frame: usize,
    ticking: bool,
}

struct Pending {
    /// The `switchboard upgrade` waiting for its answer.
    asker: Option<oneshot::Sender<Answer>>,
    /// The terminal whose key asked, and its window.
    client: Option<ClientId>,
    window: Option<Window>,
    /// The new binary said it can take over.
    checked: bool,
    /// The binary the restart execs.
    on: PathBuf,
    /// What M-p's build adds to the message after the restart.
    note: String,
    /// Why it doesn't restart is said on the screen as well as to the
    /// asker: `upgrade --latest`'s command may have gone (a Bash call
    /// timed out during the build), which its connection can't tell.
    say_too: bool,
}

/// What the check off the server's task found.
#[derive(Debug)]
pub enum UpgradeEvent {
    Checked(Result<(), String>),
    /// What M-p's build said as it went.
    Progress(super::latest::Report),
    /// The restart's line may have had its time.
    RestartedDue,
    /// The build's spinner turns and its time moves on.
    Tick,
    /// M-p's build for the terminal that asked: the binary to restart on,
    /// `None` when there is nothing new, or why the build failed.
    Built(Option<ClientId>, Result<super::latest::Brought, String>),
    /// The commits a restart brought in, read off the server's task, for
    /// its done message.
    Brought(Box<Done>, Vec<ListRow>),
}

/// The message after a restart, waiting on the commits it brought in.
#[derive(Debug)]
pub struct Done {
    client: Option<ClientId>,
    /// The `switchboard upgrade` that asked, answered with it.
    asker: Option<OwnedFd>,
    text: String,
    lost: bool,
    say_too: bool,
}

/// The most commits the done message lists.
const BROUGHT_MAX: usize = 15;

/// The done message's list from `git log --format='%h %s'`'s output, the
/// newest first, cut at `BROUGHT_MAX` with "and N more" after them.
pub fn brought_rows(log: &str) -> Vec<ListRow> {
    let all: Vec<&str> = log.lines().filter(|l| !l.trim().is_empty()).collect();
    let mut rows: Vec<ListRow> = all
        .iter()
        .take(BROUGHT_MAX)
        .map(|l| {
            let (hash, words) = l.split_once(' ').unwrap_or((l, ""));
            ListRow {
                hash: hash.to_string(),
                words: words.to_string(),
            }
        })
        .collect();
    if all.len() > BROUGHT_MAX {
        rows.push(ListRow {
            hash: String::new(),
            words: format!("and {} more", all.len() - BROUGHT_MAX),
        });
    }
    rows
}

/// The commits in `clone` from `old` to `new`, merges left out; none when
/// git can't say (a commit it lacks).
pub fn brought(clone: &Path, old: &str, new: &str) -> Vec<ListRow> {
    let out = Command::new("git")
        .arg("-C")
        .arg(clone)
        .args(["log", "--no-merges", "--format=%h %s"])
        .arg(format!("{old}..{new}"))
        .arg("--")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output();
    match out {
        Ok(o) if o.status.success() => brought_rows(&String::from_utf8_lossy(&o.stdout)),
        _ => Vec::new(),
    }
}

/// How often the build's spinner turns while it builds.
const BUILD_TICK: Duration = Duration::from_millis(250);

/// Whether a command's arguments ask for an upgrade: `upgrade` alone, so
/// its usage, or arguments it doesn't take (`--latest` with another,
/// which the binary sends as they are), restart nothing.
pub fn asks_upgrade(args: &[String]) -> bool {
    matches!(args, [upgrade] if upgrade == "upgrade")
}

mod ask;
pub use ask::{ANYWAY, LATEST_COMMAND, LATEST_ONLY_IN_CLONE, asks_latest, on_the_wire};

impl Server {
    /// An upgrade asked for, by `switchboard upgrade` (answered on `asker`)
    /// or a key on `client`: the new binary (`on`, else the path the
    /// server started from) is checked off the server's task, and the
    /// handover runs from the server's loop once it passes.
    pub fn upgrade_asked(
        &mut self,
        asker: Option<oneshot::Sender<Answer>>,
        client: Option<ClientId>,
        on: Option<PathBuf>,
    ) {
        let on = on.or_else(binary);
        let asked_on = client.and_then(|c| self.clients.get(&c));
        let pending = Pending {
            asker,
            client,
            window: asked_on.map(|c| c.overlays.front()),
            checked: false,
            on: on.clone().unwrap_or_default(),
            note: String::new(),
            say_too: false,
        };
        let u = self.part::<Upgrade>();
        if u.pending.is_some() || u.handing || u.building {
            self.upgrade_refused(pending, "it is restarting on the new build already");
            return;
        }
        let Some(binary) = on else {
            self.upgrade_refused(pending, "the binary it was started from isn't known");
            return;
        };
        self.part_mut::<Upgrade>().pending = Some(pending);
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let checked = check(&binary);
            let _ = tx.send(Event::to::<Upgrade>(UpgradeEvent::Checked(checked)));
        });
    }

    fn latest_build(&mut self, client: Option<ClientId>, asker: Option<oneshot::Sender<Answer>>) {
        let refuse =
            |server: &mut Server, asker: Option<oneshot::Sender<Answer>>, text: &str| match asker {
                Some(asker) => {
                    let _ = asker.send(Answer::Reply(Reply::fail(text.to_string())));
                }
                None => server.say(client, text),
            };
        let u = self.part::<Upgrade>();
        if u.pending.is_some() || u.handing || u.building {
            let Some(client) = client.filter(|_| asker.is_none()) else {
                refuse(
                    self,
                    asker,
                    "Switchboard is building or restarting already.",
                );
                return;
            };
            // A second press shows the build's steps, where they can show,
            // and a third takes them away again.
            if matches!(self.part_mut::<Upgrade>().shown, Some(Shown::Building(_))) {
                if self.build_steps_shown(client) {
                    self.build_steps_hide(client);
                } else if !(self.build_row_shows(client) && self.app_shows_steps(client)) {
                    self.build_steps_open(client);
                }
                return;
            }
            self.say(
                Some(client),
                "Switchboard is building or restarting already.",
            );
            return;
        }
        let Some(binary) = binary() else {
            refuse(
                self,
                asker,
                "Switchboard can't restart on the new build: the binary it was started from isn't known.",
            );
            return;
        };
        if !crate::demo::running()
            && let Some(checkout) = super::latest::checkout()
        {
            // The build row appearing is the answer; where it can't show,
            // a box says it is under way, as before the row.
            self.part_mut::<Upgrade>().shown = Some(Shown::Building(Build::new(
                checkout.main_clone,
                Instant::now(),
            )));
            self.build_changed();
            if let Some(client) = client.filter(|c| self.build_row_shows(*c)) {
                self.tip("build-row", Some(client));
            } else if let Some(client) = client {
                let text = if checkout.main_clone {
                    format!("Updating {}…", paths::tilde(&checkout.dir))
                } else {
                    format!("Building Switchboard in {}…", paths::tilde(&checkout.dir))
                };
                self.say(Some(client), &text);
            }
        }
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let u = self.part_mut::<Upgrade>();
        (u.building, u.latest_asker) = (true, asker);
        let tx = self.answers(client);
        tokio::task::spawn_blocking(move || {
            let report = |report: super::latest::Report| {
                let _ = tx
                    .queue()
                    .send(Event::to::<Upgrade>(UpgradeEvent::Progress(report)));
            };
            let result = super::latest::bring_up_to_date(&paths::home(), &binary, &report);
            tx.send(Event::to::<Upgrade>(UpgradeEvent::Built(client, result)));
        });
    }

    /// Answers the `switchboard upgrade --latest` waiting on the build, if
    /// one is, with `text` (exiting 1 unless `ok`). What it is told is
    /// said on the screen too, since the command may have gone (a Bash
    /// call timed out during a long build), which its connection can't
    /// tell.
    fn latest_answered(&mut self, text: String, ok: bool) {
        let Some(asker) = self.part_mut::<Upgrade>().latest_asker.take() else {
            return;
        };
        let reply = match ok {
            true => Reply::ok(format!("{text}\n")),
            false => Reply::fail(text),
        };
        let _ = asker.send(Answer::Reply(reply));
    }

    /// Whether the build row shows on a client's screen now: the macOS app's
    /// mission control covers its sidebar.
    fn build_row_shows(&self, client: ClientId) -> bool {
        self.has_build_row(client) && self.own_view_in_front(client).is_none()
    }

    /// Whether a client's sidebar has the build row, the macOS app's its own.
    fn has_build_row(&self, client: ClientId) -> bool {
        if self.is_native(client) {
            return settings::is_on(Key::SIDEBAR);
        }
        self.clients
            .get(&client)
            .is_some_and(|c| self.sidebar_shown(&c.session))
    }

    /// The build row as of now, for the sidebar.
    pub fn build_row(&self) -> Option<super::build_row::Row> {
        self.part::<Upgrade>().shown.as_ref()?.row(Instant::now())
    }

    /// What the build row shows changed: every client drawn again, the
    /// steps boxes up showing it too.
    fn build_changed(&mut self) {
        let working = self.build_row().is_some_and(|r| r.spins());
        if working
            && !self.part_mut::<Upgrade>().ticking
            && tokio::runtime::Handle::try_current().is_ok()
        {
            self.part_mut::<Upgrade>().ticking = true;
            self.send_later(BUILD_TICK, Event::to::<Upgrade>(UpgradeEvent::Tick));
        }
        let shown = self.part_mut::<Upgrade>().shown.clone();
        for c in self.clients.values_mut() {
            c.dirty = true;
            if let (Some(steps), Some(shown)) = (c.overlays.find_mut::<Steps>(), &shown) {
                steps.shown = shown.clone();
            }
        }
        self.frontends_restart_changed();
    }

    pub(super) fn restart_has_failed(&self) -> bool {
        matches!(self.part::<Upgrade>().shown, Some(Shown::Failed { .. }))
    }

    /// A failure's row goes from every sidebar, once it has been read.
    pub(super) fn clear_failed_restart(&mut self) {
        if self.restart_has_failed() {
            self.part_mut::<Upgrade>().shown = None;
            self.build_changed();
        }
    }

    /// The build's steps in a box beside the sidebar's build row (a click
    /// on it, or a second press of the restart). A failure's row goes once
    /// its steps have shown why.
    pub fn build_steps_open(&mut self, client: ClientId) {
        let Some(shown) = self.part_mut::<Upgrade>().shown.clone() else {
            return;
        };
        if matches!(shown, Shown::Restarted { .. }) {
            return;
        }
        self.clear_failed_restart();
        let at = self
            .part::<crate::sidebar::Sidebar>()
            .drawn
            .get(&client)
            .map(|d| (d.area.right() + 1, d.area.y + 1))
            .unwrap_or((1, 1));
        self.close_overlays(client, "build-steps");
        self.open(client, Box::new(Steps::new(shown, at)), None);
    }

    /// Whether a client has the build's steps box up.
    fn build_steps_shown(&self, client: ClientId) -> bool {
        self.clients
            .get(&client)
            .is_some_and(|c| c.overlays.find::<Steps>().is_some())
    }

    /// M-p's "Hide the restart's progress": the client's steps box closes,
    /// the build going on, its row and the word when it ends unchanged.
    pub fn build_steps_hide(&mut self, client: ClientId) {
        if self.build_steps_shown(client) {
            self.close_overlays(client, "build-steps");
        }
    }

    /// Closes every client's steps box, as the build ends.
    fn build_steps_close(&mut self) {
        let ids: Vec<ClientId> = self.clients.keys().copied().collect();
        for id in ids {
            if self.clients[&id].overlays.find::<Steps>().is_some() {
                self.close_overlays(id, "build-steps");
            }
        }
    }

    /// After a restart, the new server's row says it for `RESTARTED_FOR`,
    /// and nothing else does: no notification, which would stay until
    /// dismissed for a restart you made yourself.
    fn restarted(&mut self) {
        let hash = env!("SWITCHBOARD_COMMIT").to_string();
        self.part_mut::<Upgrade>().shown = Some(Shown::Restarted {
            hash,
            at: crate::util::now_ms() as i64,
            until: Instant::now() + super::build_row::RESTARTED_FOR,
        });
        if tokio::runtime::Handle::try_current().is_ok() {
            self.send_later(
                super::build_row::RESTARTED_FOR + Duration::from_millis(50),
                Event::to::<Upgrade>(UpgradeEvent::RestartedDue),
            );
        }
    }

    pub fn upgrade_event(&mut self, event: UpgradeEvent) {
        let checked = match event {
            UpgradeEvent::Checked(checked) => checked,
            UpgradeEvent::Progress(report) => {
                if let Some(Shown::Building(build)) = self.part_mut::<Upgrade>().shown.as_mut() {
                    match report {
                        super::latest::Report::Failed(lines) => {
                            self.part_mut::<Upgrade>().failed = lines
                        }
                        report => build.take(report, Instant::now()),
                    }
                    self.build_changed();
                }
                return;
            }
            UpgradeEvent::Brought(done, list) => {
                self.restart_done(*done, list);
                return;
            }
            UpgradeEvent::Tick => {
                let u = self.part_mut::<Upgrade>();
                u.ticking = false;
                u.frame = u.frame.wrapping_add(1);
                self.build_changed();
                return;
            }
            UpgradeEvent::RestartedDue => {
                if let Some(Shown::Restarted { until, .. }) = self.part_mut::<Upgrade>().shown
                    && Instant::now() >= until
                {
                    self.part_mut::<Upgrade>().shown = None;
                }
                self.build_changed();
                return;
            }
            UpgradeEvent::Built(client, result) => {
                self.part_mut::<Upgrade>().building = false;
                self.build_steps_close();
                let build = match self.part_mut::<Upgrade>().shown.take() {
                    Some(Shown::Building(build)) => Some(build),
                    _ => None,
                };
                let lines = std::mem::take(&mut self.part_mut::<Upgrade>().failed);
                match result {
                    Ok(super::latest::Brought {
                        on: Some(on), note, ..
                    }) => {
                        let asker = self.part_mut::<Upgrade>().latest_asker.take();
                        let by_command = asker.is_some();
                        self.upgrade_asked(asker, client, Some(on));
                        if let Some(pending) = self.part_mut::<Upgrade>().pending.as_mut() {
                            pending.note = note;
                            pending.say_too = by_command;
                            // Restarting, until the new build takes over.
                            self.part_mut::<Upgrade>().shown = build.map(|mut b| {
                                b.restarting = true;
                                Shown::Building(b)
                            });
                        }
                    }
                    Ok(super::latest::Brought {
                        on: None,
                        note,
                        behind,
                    }) => {
                        let text = match behind {
                            true => note,
                            false => format!("Already on the latest build. {note}"),
                        };
                        let text = text.trim_end().to_string();
                        self.latest_answered(text.clone(), true);
                        self.say(client, &text);
                    }
                    Err(why) => {
                        // A command's failure leaves the row as M-p's does,
                        // in every sidebar, as well as answering it.
                        let by_command = self.part_mut::<Upgrade>().latest_asker.is_some();
                        let mut text =
                            format!("Switchboard didn't build: {why}. It goes on as it was.");
                        for line in &lines {
                            text.push_str(&format!("\n{line}"));
                        }
                        self.latest_answered(text, false);
                        let is_in_any = self.clients.keys().any(|c| self.has_build_row(*c));
                        let row_seen = match client {
                            Some(c) => self.build_row_shows(c),
                            None => self.clients.keys().any(|c| self.build_row_shows(*c)),
                        };
                        let said =
                            format!("The build failed: {why}. Switchboard goes on as it was.");
                        if build.is_none() || !row_seen {
                            self.say(client, &said);
                        }
                        // The row says it failed until it is clicked, and
                        // its steps say why: kept while any sidebar has it,
                        // and for a command whether or not one does now.
                        if let Some(build) = build.filter(|_| is_in_any || by_command) {
                            self.part_mut::<Upgrade>().shown =
                                Some(Shown::Failed { build, why, lines })
                        }
                    }
                }
                self.build_changed();
                return;
            }
        };
        let Some(pending) = self.part_mut::<Upgrade>().pending.as_mut() else {
            return;
        };
        match checked {
            Ok(()) => pending.checked = true,
            Err(why) => {
                if let Some(pending) = self.part_mut::<Upgrade>().pending.take() {
                    self.upgrade_refused(pending, &why);
                }
            }
        }
    }

    /// Whether the handover is due: asked for, and the new binary checked.
    pub(super) fn upgrade_ready(&self) -> bool {
        let upgrade = self.parts.try_get::<Upgrade>();
        upgrade.is_some_and(|u| u.pending.as_ref().is_some_and(|p| p.checked))
    }

    fn upgrade_refused(&mut self, pending: Pending, why: &str) {
        // The row goes with the restart M-p's build asked for; one asked
        // while that build still runs leaves it as it is.
        let u = self.part_mut::<Upgrade>();
        if !u.building && matches!(u.shown, Some(Shown::Building(_))) {
            u.shown = None;
            self.build_changed();
        }
        let text =
            format!("Switchboard can't restart on the new build: {why}. It goes on as it was.");
        eprintln!("switchboard server: {text}");
        if pending.asker.is_none() || pending.say_too {
            self.say_in(pending.client, pending.window, &text);
        }
        if let Some(asker) = pending.asker {
            let _ = asker.send(Answer::Reply(Reply::fail(text)));
        }
    }
}

/// Runs whatever has come in and draws, as the server's loop does.
fn drain(server: &mut Server, lp: &mut Loop<'_>) {
    while let Ok(event) = lp.pane_rx.try_recv() {
        server.pane_event(event);
    }
    while let Ok(event) = lp.rx.try_recv() {
        server.handle(event);
    }
    server.draw_dirty();
}

/// The server's loop, for up to `SETTLE`, until every pane is paused and
/// the commands under way answered: a pane started meanwhile is paused
/// too, and a terminal attached meanwhile stops reading (`paused` holds
/// those told).
async fn settle(
    server: &mut Server,
    lp: &mut Loop<'_>,
    paused: &mut std::collections::HashSet<ClientId>,
) -> bool {
    let deadline = Instant::now() + SETTLE;
    loop {
        drain(server, lp);
        for slot in server.panes.values() {
            slot.pane.pause();
        }
        for (id, c) in &server.clients {
            if paused.insert(*id) {
                let _ = c.hold.send(Hold::Pause);
            }
        }
        server.frontends_pause();
        let parked = server.panes.values().all(|s| s.pane.parked());
        let answered = lp.busy.load(Ordering::SeqCst) == 0;
        if (parked && answered) || Instant::now() >= deadline {
            drain(server, lp);
            return parked;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The connection that asked, handed back by its task to be answered by
/// the new build.
async fn take_asker(asker: oneshot::Sender<Answer>) -> Option<OwnedFd> {
    let (tx, rx) = oneshot::channel();
    asker.send(Answer::Keep(tx)).ok()?;
    let stream = tokio::time::timeout(ASKER_WAIT, rx).await.ok()?.ok()?;
    stream.into_std().ok().map(OwnedFd::from)
}

/// Answers a `switchboard upgrade` on its connection.
async fn answer(stream: OwnedFd, reply: Reply) {
    let std = std::os::unix::net::UnixStream::from(stream);
    if std.set_nonblocking(true).is_err() {
        return;
    }
    let Ok(mut stream) = tokio::net::UnixStream::from_std(std) else {
        return;
    };
    let msg = ServerMsg::Reply {
        code: reply.code,
        stdout: reply.stdout.into_bytes(),
        stderr: reply.stderr.into_bytes(),
    };
    let _ = tokio::time::timeout(Duration::from_secs(2), async {
        let _ = stream.write_all(&proto::encode_server(&msg)).await;
        let _ = stream.shutdown().await;
    })
    .await;
}

/// The handover, from the server's loop once an upgrade is due: everything
/// paused and answered, the handover file written, every descriptor it
/// names left open across the exec, and the new build exec'd in this
/// process's place. Returns only when that couldn't be done, with
/// everything going on as before.
pub(super) async fn hand_over(server: &mut Server, lp: &mut Loop<'_>) {
    let upgrade = server.parts.try_get_mut::<Upgrade>();
    let Some(pending) = upgrade.and_then(|u| u.pending.take()) else {
        return;
    };
    let binary = pending.on.clone();
    let pending_note = pending.note.clone();
    server.part_mut::<Upgrade>().handing = true;
    let client = pending.client;
    let asked = (client, pending.window);
    let say_too = pending.say_too;
    let asker = match pending.asker {
        Some(asker) => take_asker(asker).await,
        None => None,
    };
    let Some(listener) = lp.acceptor.stop().await else {
        server.part_mut::<Upgrade>().handing = false;
        lp.acceptor.restart(None);
        fail(
            server,
            asker,
            asked,
            say_too,
            "its socket couldn't be handed over".into(),
        )
        .await;
        return;
    };
    // The terminals' keys wait in their sockets from here on.
    let mut paused = std::collections::HashSet::new();
    let parked = settle(server, lp, &mut paused).await;
    let why_not = if server.quit {
        Some("the server is ending".to_string())
    } else if !parked {
        Some("a pane's terminal didn't stop in time".to_string())
    } else {
        None
    };
    if let Some(why) = why_not {
        resume(server, lp, listener, Vec::new(), Vec::new());
        fail(server, asker, asked, say_too, why).await;
        return;
    }
    super::persist::finish_writing(server);
    let held = take_clients(server).await;
    let frontends = server.frontends_given_back().await;

    let file = paths::state_dir().join(FILE);
    let mut panes = Vec::new();
    for slot in server.panes.values_mut() {
        panes.push(slot.pane.hand_over());
    }
    let given_links = server.part_mut::<crate::views::Views>().given.records();
    let mut handover = Handover {
        history: Vec::new(),
        version: VERSION,
        from: crate::update::version_line(),
        from_commit: super::behind::built_from().unwrap_or_default(),
        note: pending_note,
        say_too,
        listener: listener.as_raw_fd(),
        lock: super::socket::lock_fd(),
        layout: super::persist::layout_now(server),
        panes,
        asker: asker.as_ref().map(AsRawFd::as_raw_fd),
        client: client.map(|c| c.0),
        cell: server.terminal.cell,
        agents: server.agents.records(),
        agent_dirs: server.agents.said_dirs(),
        next_pane: server.next_pane,
        next_tab: server.next_tab,
        images: Vec::new(),
        asked_cell: server.terminal.asked_cell,
        given: given_links
            .iter()
            .map(|(pane, kept)| {
                let urls = kept.iter().filter(|k| k.prompt).map(|k| k.url.clone());
                (*pane, urls.collect())
            })
            .collect(),
        given_links,
        awake_by_hand: false,
        slots: Default::default(),
        written_panes: super::persist::written_panes(server),
        coordinator: None,
        #[cfg(feature = "coordinator")]
        coordinator_state: Default::default(),
        phone_looks: Vec::new(),
        behind: Vec::new(),
        invitations: Default::default(),
        frontends: server.frontends_hand_over(&frontends),
        clients: held
            .iter()
            .filter_map(|(id, held)| {
                let c = server.clients.get(id)?;
                Some(HandedClient {
                    id: id.0,
                    fd: held.stream.as_raw_fd(),
                    session: c.session.clone(),
                    cols: c.cols,
                    rows: c.rows,
                    term: c.term.clone(),
                    idle_ms: c.activity.elapsed().as_millis() as u64,
                    // What its parser held came before the frame half read.
                    input: [server.held_keys(*id), held.input.clone()].concat(),
                    output: held.output.clone(),
                    mouse_at: c.mouse_at,
                    window: c.window,
                    native: c.native.as_ref().map(super::native::Native::hand_over),
                })
            })
            .collect(),
    };
    server.parts_hand_over(&mut handover);
    let fds = handover.fds();
    let why = match write_file(&file, &handover) {
        Err(e) => format!(
            "the handover couldn't be written to {} ({e})",
            paths::tilde(&file)
        ),
        Ok(()) => {
            eprintln!(
                "switchboard server: restarting on {} in place, handing over {} panes and {} terminals",
                paths::tilde(&binary),
                handover.panes.len(),
                handover.clients.len()
            );
            // `caffeinate -w` would wait on this pid for the new build too.
            server.parts_before_exec();
            pty::close_on_exec_all_but(&fds);
            let opened = fds.iter().all(|fd| pty::set_cloexec(*fd, false).is_ok());
            let failed = if opened {
                exec(&binary, &file)
            } else {
                io::Error::other("its descriptors couldn't be kept open")
            };
            for fd in &fds {
                let _ = pty::set_cloexec(*fd, true);
            }
            let _ = std::fs::remove_file(&file);
            format!("{} couldn't be started ({failed})", paths::tilde(&binary))
        }
    };
    resume(server, lp, listener, held, frontends);
    fail(server, asker, asked, say_too, why).await;
}

/// Every attached terminal's connection, given back by its task once what
/// is queued for it is written (for a moment at most). One leaving anyway
/// is let go; one that doesn't answer is closed with the old process.
async fn take_clients(server: &mut Server) -> Vec<(ClientId, Held)> {
    let mut asked = Vec::new();
    for (id, c) in &server.clients {
        let (tx, rx) = oneshot::channel();
        if c.hold.send(Hold::Give(tx)).is_ok() {
            asked.push((*id, rx));
        }
    }
    let mut held = Vec::new();
    for (id, rx) in asked {
        match tokio::time::timeout(ASKER_WAIT, rx).await {
            Ok(Ok(Some(h))) => held.push((id, h)),
            _ => {
                server.clients.remove(&id);
            }
        }
    }
    held
}

/// After a handover that didn't happen: the panes read and write again, the
/// terminals' connections are served again (`held`, given back, or those
/// only paused), and the socket takes connections again.
fn resume(
    server: &mut Server,
    lp: &mut Loop<'_>,
    listener: std::os::unix::net::UnixListener,
    held: Vec<(ClientId, Held)>,
    frontends: Vec<(super::frontends::ConnectionId, Held)>,
) {
    server.part_mut::<Upgrade>().handing = false;
    for slot in server.panes.values() {
        slot.pane.resume();
    }
    if held.is_empty() {
        for c in server.clients.values() {
            let _ = c.hold.send(Hold::Resume);
        }
    }
    for (id, held) in held {
        server.resume_client(id, held);
    }
    server.frontends_resume(frontends);
    lp.acceptor.restart(Some(listener));
}

/// Says why a handover didn't happen, to whoever asked.
async fn fail(
    server: &mut Server,
    asker: Option<OwnedFd>,
    (client, window): (Option<ClientId>, Option<Window>),
    say_too: bool,
    why: String,
) {
    if matches!(server.part_mut::<Upgrade>().shown, Some(Shown::Building(_))) {
        server.part_mut::<Upgrade>().shown = None;
        server.build_changed();
    }
    let text = format!("Switchboard can't restart on the new build: {why}. It goes on as it was.");
    eprintln!("switchboard server: {text}");
    if asker.is_none() || say_too {
        server.say_in(client, window, &text);
    }
    if let Some(stream) = asker {
        answer(stream, Reply::fail(text)).await;
    }
}

// ── The new build's side ────────────────────────────────────────────────────

/// Takes up what a server handed over, after the server is set up and
/// before its loop starts: each pane (`Pane::adopt`), then the sessions and
/// tabs around them, each pane's Claude's state, and the size of a cell;
/// then each program is told its size again, and whoever asked is told how
/// it went. A pane that can't be taken up is said in the log and to whoever
/// asked, and its terminal is left open, so its program isn't hung up.
pub fn adopt(server: &mut Server, mut handover: Handover) {
    let mut lost: Vec<String> = Vec::new();
    let opts: std::collections::HashMap<PaneId, _> = handover
        .layout
        .sessions
        .iter()
        .flat_map(|s| s.tabs.iter())
        .flat_map(|t| t.panes.iter())
        .map(|p| (p.id, p.opts.clone()))
        .collect();
    let extended_keys = settings::is_on(Key::EXTENDED_KEYS);
    server.terminal.cell = handover.cell;
    for handed in std::mem::take(&mut handover.panes) {
        let id = handed.id;
        let taken = adopt_pane(server, handed, extended_keys);
        match taken {
            Ok(mut pane) => {
                if let Some(cell) = server.terminal.cell {
                    pane.set_cell(cell);
                }
                pane.set_colors(server.terminal.colors);
                server.panes.insert(
                    id,
                    PaneSlot {
                        pane,
                        tab: super::TabId(0),
                        opts: opts.get(&id).cloned().unwrap_or_default(),
                        copy: None,
                        left_at: None,
                    },
                );
            }
            Err(e) => lost.push(format!("pane {id} ({e:#})")),
        }
    }
    server.next_pane = server.next_pane.max(handover.next_pane);
    server.next_tab = server.next_tab.max(handover.next_tab);
    server.terminal.asked_cell = handover.asked_cell;
    // Before the layout, which names each tab from its pane's directory.
    for (id, group, dir) in &handover.agent_dirs {
        if server.panes.contains_key(id) {
            server.agents.moved(*id, *group, dir);
        }
    }
    // The coordinator's pane is held out of the layout, which would give a
    // pane no tab holds a tab of its own, and put back as its (src/coordinator);
    // a build without the coordinator closes it.
    let coordinator = handover
        .coordinator
        .and_then(|p| Some((p, server.panes.remove(&p)?)));
    super::persist::adopt_layout(server, handover.layout.clone());
    #[cfg(feature = "coordinator")]
    if let Some((pane, mut slot)) = coordinator {
        slot.tab = crate::coordinator::TAB;
        server.panes.insert(pane, slot);
    }
    #[cfg(not(feature = "coordinator"))]
    drop(coordinator);
    server.parts_take_up(&handover);
    for (id, agent) in handover.agents {
        if server.panes.contains_key(&id) {
            server.agents.put(id, agent);
        }
    }
    if handover.given_links.is_empty() {
        for (id, links) in handover.given {
            if server.panes.contains_key(&id) {
                server
                    .part_mut::<crate::views::Views>()
                    .given
                    .put_untimed(id, links);
            }
        }
    }
    for (id, links) in handover.given_links {
        if server.panes.contains_key(&id) {
            server
                .part_mut::<crate::views::Views>()
                .given
                .put(id, links);
        }
    }
    super::persist::take_written_panes(server, handover.written_panes);
    // The one used longest ago first, so the one used last sizes its
    // session, as it did.
    let mut clients = handover.clients;
    clients.sort_by_key(|c| std::cmp::Reverse(c.idle_ms));
    for c in clients {
        if !pty::is_open(c.fd) {
            lost.push(format!("terminal {}", c.id));
            continue;
        }
        let _ = pty::set_cloexec(c.fd, true);
        // SAFETY: handed over open, and owned by nothing else here.
        let stream = unsafe { std::os::unix::net::UnixStream::from_raw_fd(c.fd) };
        if let Err(e) = server.adopt_client(
            ClientId(c.id),
            stream,
            &c.session,
            c.cols,
            c.rows,
            c.term,
            Duration::from_millis(c.idle_ms),
            c.input,
            c.output,
            c.native,
        ) {
            lost.push(format!("terminal {} ({e:#})", c.id));
        } else if let Some(client) = server.clients.get_mut(&ClientId(c.id)) {
            (client.mouse_at, client.window) = (c.mouse_at, c.window);
        }
    }
    server.frontends_take_up(std::mem::take(&mut handover.frontends));
    for slot in server.panes.values() {
        slot.pane.remind_size();
    }
    let (panes, tabs) = (server.panes.len(), server.tabs.len());
    let from = match handover.from.as_str() {
        "" => "the build before",
        from => from,
    };
    let mut text = format!(
        "Switchboard restarted on {} in place of {from}, keeping {panes} {} in {tabs} {}.",
        crate::update::version_line(),
        if panes == 1 { "pane" } else { "panes" },
        if tabs == 1 { "tab" } else { "tabs" },
    );
    if !lost.is_empty() {
        text.push_str(&format!(" It couldn't take up {}.", lost.join(", ")));
    }
    if !handover.note.is_empty() {
        text.push_str(&format!(" {}", handover.note));
    }
    eprintln!("switchboard server: {text}");
    server.restarted();
    #[cfg(feature = "phone")]
    crate::phone::serve::Phone::after_upgrade(server);
    crate::update::serve::bring_app(server);
    let asker = handover.asker.filter(|fd| pty::is_open(*fd)).map(|fd| {
        let _ = pty::set_cloexec(fd, true);
        // SAFETY: handed over open, and owned by nothing else here.
        unsafe { OwnedFd::from_raw_fd(fd) }
    });
    let done = Done {
        client: handover.client.map(ClientId),
        asker,
        text,
        lost: !lost.is_empty(),
        say_too: handover.say_too,
    };
    // The commits between the two builds, read from the clone off the
    // server's task; none to read (a release build, a build before the
    // handover named its commit) and it is said as it is.
    let new = super::behind::built_from();
    let old = Some(handover.from_commit).filter(|c| !c.is_empty());
    match (old, new) {
        (Some(old), Some(new)) if old != new && tokio::runtime::Handle::try_current().is_ok() => {
            let tx = server.tx.clone();
            tokio::task::spawn_blocking(move || {
                let list = super::latest::checkout()
                    .map(|c| brought(&c.dir, &old, &new))
                    .unwrap_or_default();
                let _ = tx.send(Event::to::<Upgrade>(UpgradeEvent::Brought(
                    Box::new(done),
                    list,
                )));
            });
        }
        _ => server.restart_done(done, Vec::new()),
    }
}

impl Server {
    /// Says the restart's done message, the commits it brought under it: to
    /// the `switchboard upgrade` that asked, and on the screen.
    fn restart_done(&mut self, done: Done, list: Vec<ListRow>) {
        let Done {
            client,
            asker,
            text,
            lost,
            say_too,
        } = done;
        match asker {
            Some(stream) => {
                let mut said = format!("{text}\n");
                if !list.is_empty() {
                    said.push_str("\nIt brought in:\n");
                    for row in &list {
                        match row.hash.as_str() {
                            "" => said.push_str(&format!("  {}\n", row.words)),
                            hash => said.push_str(&format!("  {hash} {}\n", row.words)),
                        }
                    }
                }
                let reply = if lost {
                    Reply {
                        code: 1,
                        stdout: String::new(),
                        stderr: said,
                    }
                } else {
                    Reply::ok(said)
                };
                tokio::spawn(answer(stream, reply));
                // What was lost is said on the screen too, whoever asked, and
                // everything for `upgrade --latest`, whose command may have gone.
                if lost || say_too {
                    self.say_list(client, &text, list);
                }
            }
            None => self.say_list(client, &text, list),
        }
    }
}

/// One pane taken up. The program goes on whatever happens: the terminal is
/// taken up through a copy of its descriptor, and the one handed over is
/// closed only once the copy is in use, so a pane that can't be taken up
/// leaves its terminal open.
fn adopt_pane(server: &Server, handed: HandedPane, extended_keys: bool) -> Result<Pane> {
    if !pty::is_open(handed.fd) {
        bail!("its terminal's descriptor {} isn't open", handed.fd);
    }
    let _ = pty::set_cloexec(handed.fd, true);
    let copy = pty::duplicate(handed.fd).context("copying its terminal's descriptor")?;
    let pane = Pane::adopt(
        PaneAdopt {
            id: handed.id,
            master: copy,
            pid: handed.pid,
            cols: handed.cols,
            rows: handed.rows,
            scrollback: super::server::HISTORY,
            extended_keys,
            input: handed.input,
            hung_up: handed.hung_up,
            screen: handed.screen,
            tail: handed.tail,
        },
        server.pane_tx.clone(),
    )?;
    // SAFETY: the descriptor handed over, owned by nothing else, now that
    // the pane holds its copy.
    drop(unsafe { OwnedFd::from_raw_fd(handed.fd) });
    Ok(pane)
}

super::part::core_part!(Upgrade, "the restart on a new build", UpgradeEvent => upgrade_event);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::persist::{SavedSession, SavedTab};
    use crate::mux::trail::Place;
    use crate::mux::{TabId, layout::Layout};
    use std::os::unix::fs::PermissionsExt;

    fn sample() -> Handover {
        Handover {
            history: Vec::new(),
            version: VERSION,
            from: "0.1.0 (abc)".into(),
            from_commit: "0123456789ab".into(),
            note: String::new(),
            say_too: false,
            listener: 7,
            lock: Some(3),
            layout: Saved {
                version: 1,
                sessions: vec![SavedSession {
                    name: "main".into(),
                    cols: 100,
                    rows: 30,
                    current: TabId(1),
                    last: None,
                    trail: crate::mux::trail::Trail {
                        back: vec![
                            Place::Tab(TabId(3)),
                            Place::View {
                                view: "reopen".into(),
                                over: TabId(1),
                                left: None,
                            },
                        ],
                        forward: vec![Place::Tab(TabId(5))],
                        ..Default::default()
                    },
                    sidebar_repo: None,
                    sidebar_repo_open: false,
                    sidebar_repo_recent: Vec::new(),
                    sidebar_folded: Vec::new(),
                    sidebar_notices_folded: false,
                    sidebar_width: None,
                    tabs: vec![SavedTab {
                        id: TabId(1),
                        name: String::new(),
                        layout: Layout::Pane(PaneId(4)),
                        active: PaneId(4),
                        last_pane: None,
                        zoomed: false,
                        opts: Default::default(),
                        panes: vec![crate::mux::persist::SavedPane::new(PaneId(4))],
                    }],
                }],
            },
            panes: vec![HandedPane {
                id: PaneId(4),
                fd: 9,
                pid: Some(1234),
                cols: 80,
                rows: 24,
                input: b"typed\r".to_vec(),
                hung_up: false,
                screen: "\x1b[1mhello\x1b[0m\r\n$ ".into(),
                tail: b"\x1b[3".to_vec(),
            }],
            asker: Some(11),
            client: Some(2),
            cell: Some((9, 18)),
            agents: vec![(PaneId(4), PaneAgent::default())],
            agent_dirs: vec![(PaneId(4), 1234, "/repo/wt".into())],
            clients: vec![HandedClient {
                id: 2,
                fd: 12,
                session: "main".into(),
                cols: 100,
                rows: 30,
                term: "xterm-ghostty".into(),
                idle_ms: 1500,
                input: vec![1, 0, 0],
                output: b"\x1b[H".to_vec(),
                mouse_at: Some((40, 12)),
                window: crate::mux::terminal::Window {
                    cell: Some((9, 18)),
                    scale: Some(200),
                },
                native: Some(crate::mux::native::Handed {
                    views: Vec::new(),
                    version: 1,
                    pictures: vec![(u64::MAX, 64)],
                    on: Some(crate::mux::native::wire::On {
                        tab: TabId(3),
                        pane: Some(PaneId(4)),
                    }),
                    last: Some(TabId(2)),
                    trail: Default::default(),
                    panes: vec![crate::mux::native::wire::On {
                        tab: TabId(1),
                        pane: Some(PaneId(2)),
                    }],
                    repositories: [("main".into(), "/home/sam/web".into())].into(),
                    notices: true,
                    behind: true,
                    quick_look: true,
                    own_views: crate::mux::native::own_views::OwnViews::new(true),
                }),
            }],
            next_pane: 9,
            next_tab: 4,
            images: vec![(
                PaneId(4),
                vec![
                    crate::mux::sixel::kitty::Handed {
                        id: 77,
                        path: "/tmp/notes/.attachments/a.png".into(),
                        placed: true,
                        cols: Some(30),
                        rows: Some(6),
                        data: None,
                    },
                    crate::mux::sixel::kitty::Handed {
                        id: 78,
                        path: String::new(),
                        placed: true,
                        cols: Some(10),
                        rows: Some(2),
                        data: Some("iVBORw0KGgo=".into()),
                    },
                ],
            )],
            asked_cell: Some((10, 20)),
            given: vec![(PaneId(4), vec!["https://a.example/1".into()])],
            given_links: vec![(
                PaneId(4),
                vec![crate::views::given::Kept {
                    url: "https://b.example/2".into(),
                    at: Some(7),
                    prompt: true,
                }],
            )],
            awake_by_hand: true,
            slots: {
                let mut board = crate::slots::Board::default();
                board.report(crate::slots::Use {
                    pid: 42,
                    child: Some(43),
                    pane: PaneId(4),
                    kind: crate::slots::Kind::Build,
                    hold: crate::slots::Hold::Holding { index: 0, cap: 2 },
                    since: 100,
                    came: 100_000,
                    command: "cargo build".into(),
                });
                board
            },
            written_panes: Some(5),
            coordinator: None,
            #[cfg(feature = "coordinator")]
            coordinator_state: Default::default(),
            behind: vec![2],
            invitations: Default::default(),
            frontends: Default::default(),
            phone_looks: vec![(
                PaneId(4),
                vec![crate::remote::looks::Kept {
                    transcript: PathBuf::from("/t/s.jsonl"),
                    look: crate::remote::looks::Look {
                        at: 5,
                        images: vec!["0123456789abcdef0123456789abcdef.png".into()],
                        titles: vec!["tab-3 shot.png".into()],
                        before_after: false,
                    },
                }],
            )],
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("sb-upgrade-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_handover_reads_back_as_written_once_and_privately() {
        let dir = temp_dir("file");
        let file = dir.join(FILE);
        std::fs::write(&file, "left from before").unwrap();
        write_file(&file, &sample()).unwrap();
        let mode = std::fs::metadata(&file).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "what panes show is yours alone");
        let read = read_file(&file).unwrap();
        assert!(!file.exists(), "removed once read");
        assert_eq!(read.panes, sample().panes);
        assert_eq!(read.clients, sample().clients);
        assert_eq!(read.layout, sample().layout);
        assert_eq!(
            (read.listener, read.lock, read.asker),
            (7, Some(3), Some(11))
        );
        assert_eq!(read.cell, Some((9, 18)));
        assert_eq!(read.agent_dirs, sample().agent_dirs);
        assert_eq!(read.images, sample().images);
        assert_eq!(read.asked_cell, Some((10, 20)));
        assert_eq!(read.given_links, sample().given_links, "the links timed");
        assert!(read.awake_by_hand);
        assert_eq!(read.slots, sample().slots, "the queue's slots carried");
        assert_eq!(read.written_panes, Some(5));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_handover_from_before_pictures_were_carried_reads_with_none() {
        let mut json = serde_json::to_value(sample()).unwrap();
        let fields = json.as_object_mut().unwrap();
        fields.remove("images");
        fields.remove("asked_cell");
        fields.remove("awake_by_hand");
        fields.remove("written_panes");
        fields.remove("from_commit");
        let read: Handover = serde_json::from_value(json).unwrap();
        assert_eq!(read.from_commit, "", "no commit, so the message lists none");
        assert_eq!(read.written_panes, None);
        assert!(read.images.is_empty());
        assert_eq!(read.asked_cell, None);
        assert!(!read.awake_by_hand, "nothing held by hand");
    }

    #[test]
    fn a_handover_from_before_claudes_directories_were_carried_reads_with_none() {
        let mut json = serde_json::to_value(sample()).unwrap();
        json.as_object_mut().unwrap().remove("agent_dirs");
        let read: Handover = serde_json::from_value(json).unwrap();
        assert!(read.agent_dirs.is_empty());
        assert_eq!(read.agents, sample().agents, "the rest is taken up");
        assert_eq!(read.panes, sample().panes);
    }

    #[test]
    fn a_restart_lists_the_commits_between_the_builds_newest_first() {
        let dir = temp_dir("brought");
        let git = |args: &[&str]| {
            let out = Command::new("git")
                .arg("-C")
                .arg(&dir)
                .args(args)
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{}",
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "-q", "--allow-empty", "-m", "Old build"]);
        let old = git(&["rev-parse", "--short=12", "HEAD"]);
        for words in ["First", "Second", "Third"] {
            git(&["commit", "-q", "--allow-empty", "-m", words]);
        }
        let new = git(&["rev-parse", "--short=12", "HEAD"]);
        let list = brought(&dir, &old, &new);
        let words: Vec<&str> = list.iter().map(|r| r.words.as_str()).collect();
        assert_eq!(words, ["Third", "Second", "First"]);
        assert!(list.iter().all(|r| r.hash.len() >= 7), "{list:?}");
        assert!(
            brought(&dir, "0123456789ab", &new).is_empty(),
            "a commit it lacks"
        );
        std::fs::remove_dir_all(&dir).unwrap();

        let log: String = (1..=18).map(|n| format!("h{n} Commit {n}\n")).collect();
        let rows = brought_rows(&log);
        assert_eq!(rows.len(), BROUGHT_MAX + 1);
        assert_eq!(rows[0].words, "Commit 1");
        assert_eq!(rows[BROUGHT_MAX - 1].hash, "h15");
        assert_eq!(rows[BROUGHT_MAX].hash, "");
        assert_eq!(rows[BROUGHT_MAX].words, "and 3 more");
    }

    #[test]
    fn another_version_or_garbage_is_refused() {
        let dir = temp_dir("refused");
        let file = dir.join(FILE);
        let mut other = sample();
        other.version = VERSION + 1;
        write_file(&file, &other).unwrap();
        assert!(read_file(&file).is_err());
        std::fs::write(&file, "{").unwrap();
        assert!(read_file(&file).is_err());
        assert!(!file.exists(), "removed even so");
        assert!(read_file(&file).is_err(), "and none is no handover");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_a_binary_that_answers_this_version_passes() {
        use crate::stand_in::Release;
        let dir = temp_dir("check");
        // Stand-in builds, each a switchboard in a folder of its own, as
        // strict as one about its name and commands.
        let build =
            |name: &str, release: Release| release.install(&dir.join(name).join("switchboard"));
        let right = build("right", Release::new("0.3.0").handover(VERSION));
        assert_eq!(check(&right), Ok(()));
        let other = build("other", Release::new("0.4.0").handover(VERSION + 1));
        assert!(check(&other).unwrap_err().contains("format"));
        // One from before upgrades, whose server knew no such option.
        let old = build("old", Release::new("0.1.0"));
        assert!(check(&old).unwrap_err().contains("before upgrades"));
        assert!(
            check(&dir.join("missing"))
                .unwrap_err()
                .contains("couldn't be run")
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn only_the_upgrade_itself_is_taken_from_the_commands() {
        let args = |a: &[&str]| a.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(asks_upgrade(&args(&["upgrade"])));
        assert!(!asks_upgrade(&args(&["upgrade", "--help"])));
        assert!(asks_latest(&on_the_wire(args(&["upgrade", "--latest"]))));
        assert_eq!(
            on_the_wire(args(&["upgrade", "--latest", "--anyway"])),
            args(&[LATEST_COMMAND, ANYWAY])
        );
        assert_eq!(on_the_wire(args(&["upgrade"])), args(&["upgrade"]));
        assert!(!asks_upgrade(&args(&[LATEST_COMMAND])));
        assert!(!asks_upgrade(&on_the_wire(args(&[
            "upgrade", "--latest", "--help"
        ]))));
        assert!(!asks_upgrade(&args(&["upgrade", "--now"])));
        assert!(!asks_upgrade(&args(&["list"])));
        assert!(!asks_upgrade(&[]));
    }
}

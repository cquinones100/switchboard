//! The one wait for what a terminal sends (a key, the mouse, a paste, a new
//! size) that every program of ours reading its keys with crossterm uses, so
//! each ends once its terminal is gone or it is told to end.
//!
//! crossterm's own `event::poll` and `event::read` don't return once the
//! terminal has closed: a read of it then gives nothing at once, and
//! crossterm reads again forever, a whole core's worth, never coming back
//! to a loop that would look at a signal. So crossterm is read on a thread
//! of its own, and the program waits for what that thread hands it, looking
//! between short waits at whether the terminal is still there and whether a
//! signal came: whatever the thread is stuck in ends with the process.
//!
//! A program that reads its keys its own way (Notes, the code viewer) asks
//! `ended` alone, at each turn of its loop. A question asked before the
//! terminal is handed to another program (`claude-here`'s sessions) reads
//! crossterm itself, since the thread here would go on taking that program's
//! keys, and leaves the signals to end it at once, as does the one token
//! `setup slack-user` asks for.

use std::io;
use std::os::fd::RawFd;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event};

/// How often a wait looks at whether the program is to end.
const LOOK: Duration = Duration::from_millis(100);

/// What came of a wait.
#[derive(Debug, PartialEq)]
pub enum Next {
    Event(Event),
    /// Nothing within the time given.
    Quiet,
    /// The terminal is gone, or the program was told to end: no event comes
    /// any more, and the program closes as it does on its own key.
    Gone,
}

/// Set by SIGHUP or SIGTERM, once `end_on_signals` catches them.
static SIGNALED: AtomicBool = AtomicBool::new(false);

/// Set by SIGHUP alone.
static HUNG_UP: AtomicBool = AtomicBool::new(false);

extern "C" fn on_signal(signal: libc::c_int) {
    if signal == libc::SIGHUP {
        HUNG_UP.store(true, Ordering::Relaxed);
    }
    SIGNALED.store(true, Ordering::Relaxed);
}

/// SIGHUP and SIGTERM (the pane closed, the server ended, a `kill`) make
/// `ended` true rather than ending the process at once, for a program with
/// something to put away first.
pub fn end_on_signals() {
    terminal();
    for signal in [libc::SIGHUP, libc::SIGTERM] {
        // SAFETY: a handler that only stores to an atomic.
        unsafe {
            libc::signal(signal, on_signal as *const () as libc::sighandler_t);
        }
    }
}

/// Whether the program is to end: a signal `end_on_signals` caught, or its
/// terminal closed.
pub fn ended() -> bool {
    SIGNALED.load(Ordering::Relaxed) || terminal().is_some_and(is_gone)
}

/// Whether the program's terminal was taken from it, rather than the program
/// told to end in it: its pane is closed, or already another program's
/// (`mux::respawn` starts the new one first), so what is known by the pane,
/// its marks and its socket, is no longer this program's to put away.
pub fn hung_up() -> bool {
    HUNG_UP.load(Ordering::Relaxed) || terminal().is_some_and(is_gone)
}

/// The program's terminal, as it was when first asked for: its stdin, else
/// its stdout when its stdin is something piped to it, which ends without
/// the terminal closing. Kept, since a closed terminal no longer says it is
/// one.
fn terminal() -> Option<RawFd> {
    static TERMINAL: OnceLock<Option<RawFd>> = OnceLock::new();
    *TERMINAL.get_or_init(|| {
        [libc::STDIN_FILENO, libc::STDOUT_FILENO]
            .into_iter()
            .find(|&fd| is_terminal(fd))
    })
}

fn is_terminal(fd: RawFd) -> bool {
    // SAFETY: isatty only asks about the descriptor.
    unsafe { libc::isatty(fd) == 1 }
}

/// Whether the terminal that was on `fd` has closed.
fn is_gone(fd: RawFd) -> bool {
    // Asked for by name: macOS says nothing of a hangup to a poll that asks
    // for nothing. It can't look at `/dev/tty` at all and says POLLNVAL,
    // which is no hangup: a terminal opened so tells of its end by SIGHUP.
    let mut poll = libc::pollfd {
        fd,
        events: libc::POLLHUP,
        revents: 0,
    };
    // SAFETY: one pollfd, owned here, and no wait.
    let said = unsafe { libc::poll(&raw mut poll, 1, 0) };
    let has_hung_up = said > 0 && poll.revents & (libc::POLLHUP | libc::POLLERR) != 0;
    has_hung_up || !is_terminal(fd)
}

/// The next event within `within`, from crossterm's reader, which starts
/// with the first call: a program asks its terminal for anything else
/// (`terminal::ask`) before then.
pub fn next(within: Duration) -> Next {
    static READER: LazyLock<Mutex<Receiver<io::Result<Event>>>> = LazyLock::new(|| {
        let (tx, rx) = channel();
        std::thread::spawn(move || {
            loop {
                let read = event::read();
                let has_failed = read.is_err();
                if tx.send(read).is_err() || has_failed {
                    return;
                }
            }
        });
        Mutex::new(rx)
    });
    let events = READER.lock().unwrap_or_else(PoisonError::into_inner);
    wait(&events, within, ended)
}

/// Waits for an event on `events`, looking at `ended` between.
fn wait(events: &Receiver<io::Result<Event>>, within: Duration, ended: impl Fn() -> bool) -> Next {
    let until = Instant::now() + within;
    loop {
        if ended() {
            return Next::Gone;
        }
        let left = until.saturating_duration_since(Instant::now());
        match events.recv_timeout(left.min(LOOK)) {
            Ok(Ok(event)) => return Next::Event(event),
            Ok(Err(_)) | Err(RecvTimeoutError::Disconnected) => return Next::Gone,
            Err(RecvTimeoutError::Timeout) if left <= LOOK => return Next::Quiet,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_terminal_is_gone_once_its_other_end_closes() {
        let (mut ours, mut theirs) = (-1, -1);
        // SAFETY: openpty fills the two descriptors; no name, termios or size.
        let made = unsafe {
            libc::openpty(
                &raw mut ours,
                &raw mut theirs,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        assert_eq!(made, 0, "openpty");
        assert!(!is_gone(theirs));
        // A key waiting to be read is no hangup.
        // SAFETY: two bytes from a static.
        assert_eq!(unsafe { libc::write(ours, b"q\n".as_ptr().cast(), 2) }, 2);
        assert!(!is_gone(theirs));
        // SAFETY: the descriptors openpty made, each closed once.
        unsafe { libc::close(ours) };
        assert!(is_gone(theirs));
        // SAFETY: as above.
        unsafe { libc::close(theirs) };
    }

    #[test]
    fn a_wait_gives_an_event_the_quiet_and_the_end() {
        let (tx, rx) = channel();
        tx.send(Ok(Event::FocusGained)).unwrap();
        let short = Duration::from_millis(5);
        assert_eq!(wait(&rx, short, || false), Next::Event(Event::FocusGained));
        assert_eq!(wait(&rx, short, || false), Next::Quiet);
        // However long the wait, the end is seen within a look or two.
        let start = Instant::now();
        let ended = || start.elapsed() > Duration::from_millis(150);
        assert_eq!(wait(&rx, Duration::from_secs(3600), ended), Next::Gone);
        // A reader that failed gives no event any more.
        tx.send(Err(io::Error::other("closed"))).unwrap();
        assert_eq!(wait(&rx, short, || false), Next::Gone);
        drop(tx);
        assert_eq!(wait(&rx, short, || false), Next::Gone);
    }
}

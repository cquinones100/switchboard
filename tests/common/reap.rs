//! Ending what the tests started, so a run leaves nothing behind: a pane's
//! background job, a program that ignores its terminal closing, a server
//! started detached. Three layers, each for what the one before can't see:
//!
//! - `Family`: a server's processes, found through their parents, groups and
//!   sessions while it runs, and ended with the test (`TestServer`'s drop, which a
//!   failed test's unwinding runs too);
//! - `end_homed_in`: whatever runs with a home or a state directory inside
//!   a test's temporary directory, ended as the directory goes
//!   (`TempDir`), which finds what a test started detached. A Mac shows the
//!   environment of our own programs alone, not of the system's (`sh`,
//!   `yes`), which the other two find;
//! - the reaper: a process beside the run, one for each test binary, that
//!   keeps the family of the binary itself as it changes and ends what is
//!   left of it once the binary is gone, however it went, killed included.
//!
//! A process is known by its pid and when it started, checked before it is
//! sent a signal, so a pid handed out again is never taken for the test's;
//! and one is only ever added for what it is to a process known to be
//! running, never by its name.

use std::collections::{HashMap, HashSet};
use std::os::unix::process::CommandExt;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Once;
use std::time::{Duration, SystemTime};

use switchboard::mux::procinfo;

/// How often the reaper looks at what the run has started.
const LOOK: Duration = Duration::from_millis(500);

/// The pid of the test binary a reaper is for, in its environment.
const REAPER_FOR: &str = "SWITCHBOARD_TEST_REAPER_FOR";

/// A process and what it started, whether or not the ones between still run.
pub struct Family {
    root: u32,
    /// Each running member, and when it started.
    members: HashMap<u32, SystemTime>,
}

impl Family {
    pub fn of(root: u32) -> Family {
        let mut family = Family {
            root,
            members: HashMap::new(),
        };
        family.add(root);
        family.look();
        family
    }

    fn add(&mut self, pid: u32) {
        if pid != std::process::id()
            && let Some(started) = procinfo::started_at(pid)
        {
            self.members.insert(pid, started);
        }
    }

    /// Lets the members that ended go, and takes in what the others started:
    /// their children, and the rest of a group or a session one leads (not
    /// the root's, which may be the shell pipeline the tests were run in).
    pub fn look(&mut self) {
        self.members.retain(|&pid, started| is_still(pid, *started));
        let mut others: Vec<(u32, [u32; 3])> = procinfo::all_usage()
            .iter()
            .filter(|p| !self.members.contains_key(&p.pid) && p.pid != std::process::id())
            .map(|p| (p.pid, [p.ppid, group_of(p.pid), session_of(p.pid)]))
            .collect();
        loop {
            let (related, rest): (Vec<_>, Vec<_>) =
                others.into_iter().partition(|(_, [parent, leads @ ..])| {
                    self.members.contains_key(parent)
                        || leads
                            .iter()
                            .any(|l| *l != self.root && self.members.contains_key(l))
                });
            if related.is_empty() {
                return;
            }
            for (pid, _) in related {
                self.add(pid);
            }
            others = rest;
        }
    }

    /// Ends every member but the root, and what they start meanwhile.
    pub fn end(&mut self) {
        let mut ended = HashSet::new();
        loop {
            self.look();
            let running: Vec<u32> = self
                .members
                .keys()
                .copied()
                .filter(|pid| *pid != self.root && !ended.contains(pid))
                .collect();
            if running.is_empty() {
                return;
            }
            for pid in running {
                // SAFETY: a signal to a process just seen to be the one the
                // tests started.
                unsafe { libc::kill(pid as libc::pid_t, libc::SIGKILL) };
                ended.insert(pid);
            }
        }
    }
}

/// Whether `pid` is still the process that started at `started`. Linux works
/// the time out from the clock, which may be set right by a moment between.
fn is_still(pid: u32, started: SystemTime) -> bool {
    procinfo::started_at(pid).is_some_and(|now| {
        let apart = now
            .duration_since(started)
            .unwrap_or_else(|earlier| earlier.duration());
        apart < Duration::from_secs(2)
    })
}

fn group_of(pid: u32) -> u32 {
    // SAFETY: getpgid only reads.
    unsafe { libc::getpgid(pid as libc::pid_t) }
        .try_into()
        .unwrap_or(0)
}

fn session_of(pid: u32) -> u32 {
    // SAFETY: getsid only reads.
    unsafe { libc::getsid(pid as libc::pid_t) }
        .try_into()
        .unwrap_or(0)
}

/// Ends every process whose home or state directory, or the managed settings
/// it is given, is `dir` or in it, and what each started.
pub fn end_homed_in(dir: &Path) {
    end_homed(SystemTime::UNIX_EPOCH, |home| {
        Path::new(home).starts_with(dir)
    });
}

/// Ends every process started since `since` of which `is_ours` takes one of
/// those, and what each started.
fn end_homed(since: SystemTime, is_ours: impl Fn(&str) -> bool) {
    // The last is all a `switchboard try`'s server, whose home is the try's
    // own, keeps of the test that started it.
    const HOMES: [&str; 3] = [
        "HOME=",
        "SWITCHBOARD_STATE_DIR=",
        "SWITCHBOARD_CLAUDE_MANAGED_SETTINGS=",
    ];
    let homed = procinfo::all_usage()
        .into_iter()
        .map(|p| p.pid)
        .filter(|&pid| {
            pid != std::process::id()
                && environment_of(pid).is_some_and(|text| {
                    text.split(|&b| b == 0).any(|var| {
                        std::str::from_utf8(var).is_ok_and(|var| {
                            HOMES
                                .iter()
                                .any(|key| var.strip_prefix(key).is_some_and(&is_ours))
                        })
                    })
                })
        });
    let mut family = Family {
        root: 0,
        members: HashMap::new(),
    };
    for pid in homed {
        family.add(pid);
    }
    family.members.retain(|_, started| *started >= since);
    if !family.members.is_empty() {
        family.end();
    }
}

/// A process's environment, each variable ended by a NUL: nothing for
/// another user's.
#[cfg(target_os = "linux")]
fn environment_of(pid: u32) -> Option<Vec<u8>> {
    std::fs::read(format!("/proc/{pid}/environ")).ok()
}

/// A process's arguments and then its environment, each ended by a NUL:
/// nothing for another user's, and the arguments alone for a program of the
/// system's.
#[cfg(target_os = "macos")]
fn environment_of(pid: u32) -> Option<Vec<u8>> {
    let mut mib = [
        libc::CTL_KERN,
        libc::KERN_PROCARGS2,
        libc::c_int::try_from(pid).ok()?,
    ];
    let mut text = vec![0u8; 1 << 20];
    let mut size = text.len();
    // SAFETY: the buffer is as long as the size given, which the kernel sets
    // to what it wrote.
    let read = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            mib.len() as u32,
            text.as_mut_ptr().cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    text.truncate(size);
    (read == 0).then_some(text)
}

/// Starts this test binary's reaper, once: the binary itself, run again for
/// `the_reaper` alone in a session of its own, so a Ctrl-C or a hangup that
/// ends the run doesn't end it too, and with nothing of the environment.
pub fn watch_this_run() {
    static STARTED: Once = Once::new();
    STARTED.call_once(|| {
        let module = module_path!().split_once("::").expect("a module").1;
        let mut reaper = Command::new(std::env::current_exe().expect("this binary"));
        reaper
            .args([&format!("{module}::the_reaper"), "--exact"])
            .env_clear()
            .env(REAPER_FOR, std::process::id().to_string())
            .current_dir("/")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        // SAFETY: setsid is async-signal-safe.
        unsafe {
            reaper.pre_exec(|| {
                libc::setsid();
                Ok(())
            });
        }
        // Never waited for: it outlives this process, to end what is left.
        #[allow(clippy::zombie_processes)]
        let _reaper = reaper.spawn().expect("the reaper starts");
    });
}

/// Not a test: what `watch_this_run` runs, which passes at once in the run
/// itself. It is the binary's child until the binary is gone.
#[test]
fn the_reaper() {
    let Some(run) = std::env::var(REAPER_FOR).ok().and_then(|p| p.parse().ok()) else {
        return;
    };
    let mut family = Family::of(run);
    // Gone already, its pid may be another's.
    if std::os::unix::process::parent_id() != run {
        return;
    }
    let started = family.members.get(&run).copied();
    while std::os::unix::process::parent_id() == run {
        family.look();
        std::thread::sleep(LOOK);
    }
    family.end();
    // What it started detached between two looks, by the temporary
    // directories it named after itself.
    if let Some(started) = started {
        let named = format!("-{run}-");
        end_homed(started, |home| {
            let home = home.strip_prefix("/private").unwrap_or(home);
            home.strip_prefix("/tmp/")
                .and_then(|rest| rest.split('/').next())
                .and_then(|dir| dir.rsplit_once(&named))
                .is_some_and(|(_, n)| n.parse::<u32>().is_ok())
        });
    }
}

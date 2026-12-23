//! The macOS app brought to this binary's build, `switchboard update --app`:
//! the app and the server must speak exactly the same version of the native
//! protocol (src/mux/native), so a server that restarts on a new build runs
//! this once it has taken over (`serve::bring_app`), and the app runs it when
//! it finds itself older than the server. It installs no app where there is
//! none.
//!
//! The app of a release's build is that release's, checked as `switchboard
//! update` checks it. A build from a clone has its app built from the very
//! commit it was made from, with macos/build.sh (which needs Xcode), in a
//! folder of its own under `~/.cache/switchboard/app-build`, so neither the
//! clone's checkout nor what is uncommitted there matters; and only when that
//! commit changes macos/ from the app's own, since nothing else reaches the
//! app. An app of a newer build is left as it is: it offers to bring the
//! server to its build itself. So, after a restart on a build from a clone,
//! is one built from a commit the binary's lacks, or from changes no commit
//! held, which may be newer, unless the update of the app itself was asked
//! for. A release goes by the versions alone.
//!
//! An app that is open goes on running the code it started with, whoever
//! replaced its files (install.sh and `switchboard update` do as well), so
//! one that started before the installed one was put there is ended and
//! opened again.

use std::fs;
use std::os::fd::AsRawFd;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result, anyhow, bail};

use super::{Version, install, release};
use crate::mux::{behind, latest, procinfo};
use crate::{paths, platform, util, worktree};

/// Whether the app at `app` is the one `version`'s release carries, by what
/// macos/build.sh wrote in its Info.plist.
pub fn is_release_of(app: &Path, version: &Version) -> bool {
    install::app_says(app, "SwitchboardRelease").as_deref() == Some("yes")
        && install::app_version(app).as_ref() == Some(version)
}

/// Brings the installed app to this binary's build, and opens it again when
/// it was open on another, as the module's comment says; `is_asked` when a
/// person asked for the app rather than for a restart.
pub fn bring_to_this_build(is_asked: bool) -> Result<()> {
    // The server's restart and the app may ask at once: the second waits,
    // then finds it done.
    let _alone = lock()?;
    let app = install::installed_app()
        .ok_or_else(|| anyhow!("there is no {} in ~/Applications", install::MAC_BUNDLE))?;
    let is_replaced = match latest::checkout() {
        Some(checkout) => from_clone(&app, &checkout.dir, is_asked)?,
        None if super::is_release_build() || super::looks_by_itself() => from_release(&app)?,
        None => bail!("this switchboard was built from source, and its clone isn't known"),
    };
    // Listed now, since one may have been opened, or quit, while the new one
    // was built.
    let since = match is_replaced {
        true => Some(SystemTime::now()),
        false => installed_at(&app),
    };
    let old: Vec<Open> = Open::all(&app)
        .into_iter()
        .filter(|o| since.is_some_and(|at| o.started < at))
        .collect();
    if old.is_empty() {
        println!("{} is up to date.", paths::tilde(&app));
        return Ok(());
    }
    old.iter().for_each(Open::end);
    platform::open(&app.to_string_lossy()).context("the app was updated but couldn't be opened")?;
    println!("Opened {} again.", paths::tilde(&app));
    Ok(())
}

/// Held until it is dropped, or this process ends.
fn lock() -> Result<fs::File> {
    let dir = paths::state_dir();
    fs::create_dir_all(&dir)?;
    let file = fs::File::create(dir.join("app-update.lock"))?;
    // SAFETY: a lock on a file open here.
    if unsafe { libc::flock(file.as_raw_fd(), libc::LOCK_EX) } != 0 {
        return Err(std::io::Error::last_os_error()).context("couldn't wait for another update");
    }
    Ok(file)
}

/// Puts this version's release's app in place of an older one; gives whether
/// it did. One of this version built from source is no older: a release is
/// made from the commit that sets its version.
fn from_release(app: &Path) -> Result<bool> {
    let current = Version::current();
    if install::app_version(app).is_some_and(|v| v >= current) {
        return Ok(false);
    }
    let releases = util::block_on(release::list("switchboard update"))?;
    let release = releases
        .iter()
        .find(|r| r.version == current)
        .ok_or_else(|| anyhow!("there is no release {current}"))?;
    let archive =
        super::download_app(release)?.ok_or_else(|| anyhow!("release {current} has no app"))?;
    super::replace_app(app, &archive)?;
    Ok(true)
}

/// Builds the app of the commit this binary was made from, and puts it in
/// place of one that lacks a change to macos/; gives whether it did.
fn from_clone(app: &Path, clone: &Path, is_asked: bool) -> Result<bool> {
    let commit = behind::built_from()
        .ok_or_else(|| anyhow!("this switchboard doesn't say which commit it was built from"))?;
    let says_yes = |args: &[&str]| worktree::git(clone, args).is_ok();
    if !says_yes(&["cat-file", "-e", &format!("{commit}^{{commit}}")]) {
        bail!("{} doesn't have its commit, {commit}", paths::tilde(clone));
    }
    if install::app_version(app).is_some_and(|v| v > Version::current()) {
        return Ok(false);
    }
    // An app from before the commit was written there is older.
    if let Some(its) = install::app_says(app, "SwitchboardCommit") {
        let has = |a: &str, b: &str| says_yes(&["merge-base", "--is-ancestor", b, a]);
        let is_newer = has(&its, &commit);
        let is_same = says_yes(&["diff", "--quiet", &its, &commit, "--", "macos"]);
        let is_older = has(&commit, &its);
        if is_newer || is_same || !(is_older || is_asked) {
            return Ok(false);
        }
    }
    // It runs the clone's build.sh and Package.swift.
    latest::may_build(clone).map_err(|why| anyhow!(why))?;
    let built = build(clone, &commit)?;
    install::replace_bundle_with(app, |folder| {
        fs::rename(&built, folder.join(install::MAC_BUNDLE))
            .with_context(|| format!("couldn't move {}", paths::tilde(&built)))
    })
    .context("the app wasn't replaced")?;
    println!("Updated {} to {commit}.", paths::tilde(app));
    Ok(true)
}

/// Builds `commit`'s app and gives its bundle. What Swift built before is
/// kept, so it builds only what changed.
fn build(clone: &Path, commit: &str) -> Result<PathBuf> {
    let dir = paths::home_join(".cache/switchboard/app-build");
    let sources = dir.join("macos");
    fs::create_dir_all(&sources)?;
    for entry in fs::read_dir(&sources)? {
        let entry = entry?;
        if entry.file_name() == ".build" {
            continue;
        }
        let path = entry.path();
        match entry.file_type()?.is_dir() {
            true => fs::remove_dir_all(&path)?,
            false => fs::remove_file(&path)?,
        }
    }
    let archive = dir.join("sources.tar");
    let output = format!("--output={}", archive.display());
    worktree::git(
        clone,
        &[
            "archive",
            "--format=tar",
            &output,
            commit,
            "macos",
            "Cargo.toml",
        ],
    )
    .with_context(|| format!("couldn't read {commit}'s app"))?;
    tar::Archive::new(fs::File::open(&archive)?).unpack(&dir)?;
    let _ = fs::remove_file(&archive);

    println!("Building the macOS app at {commit}…");
    let ran = Command::new("/bin/sh")
        .arg(sources.join("build.sh"))
        .env("SWITCHBOARD_COMMIT", commit)
        .env_remove("SWITCHBOARD_RELEASE")
        .stdin(Stdio::null())
        .output()
        .context("macos/build.sh couldn't be run")?;
    if !ran.status.success() {
        // Swift says its errors on stdout.
        let said = [ran.stdout, ran.stderr].concat();
        let said = String::from_utf8_lossy(&said);
        bail!("the app didn't build: {}", failure(&said));
    }
    Ok(sources.join("build").join(install::MAC_BUNDLE))
}

/// What a failed build says, in a line: its first error, else its last line.
fn failure(said: &str) -> &str {
    let mut lines = said.lines().map(str::trim).filter(|l| !l.is_empty());
    lines
        .clone()
        .find(|l| l.contains("error:"))
        .or_else(|| lines.next_back())
        .unwrap_or("macos/build.sh failed")
}

/// When the app was put there: its files are made as it is, and keep that
/// time whatever date the archive gives them.
fn installed_at(app: &Path) -> Option<SystemTime> {
    let meta = fs::metadata(app.join("Contents/Info.plist")).ok()?;
    let since = Duration::new(meta.ctime().try_into().ok()?, meta.ctime_nsec() as u32);
    Some(SystemTime::UNIX_EPOCH + since)
}

/// A process running the installed app.
struct Open {
    pid: u32,
    started: SystemTime,
}

/// How long an app told to end has before it is killed.
const END_WAIT: Duration = Duration::from_secs(5);

impl Open {
    fn all(app: &Path) -> Vec<Open> {
        const PROGRAM: &str = "Contents/MacOS/Switchboard";
        let Ok(app) = fs::canonicalize(app) else {
            return Vec::new();
        };
        // By its bundle, the path it was started by naming the new one now.
        let runs_it = |pid: u32| {
            let args = procinfo::args_of(pid).unwrap_or_default();
            let bundle = args.first().and_then(|a| a.strip_suffix(PROGRAM));
            bundle.is_some_and(|b| fs::canonicalize(b).is_ok_and(|b| b == app))
        };
        procinfo::all_usage()
            .into_iter()
            .filter(|p| p.name == "Switchboard" && runs_it(p.pid))
            .filter_map(|p| {
                let started = procinfo::started_at(p.pid)?;
                Some(Open {
                    pid: p.pid,
                    started,
                })
            })
            .collect()
    }

    fn is_running(&self) -> bool {
        procinfo::started_at(self.pid) == Some(self.started)
    }

    fn end(&self) {
        let signal = |signal| {
            if self.is_running() {
                // SAFETY: a signal to the process just found running.
                unsafe { libc::kill(self.pid as libc::pid_t, signal) };
            }
        };
        signal(libc::SIGTERM);
        let deadline = Instant::now() + END_WAIT;
        while self.is_running() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(50));
        }
        signal(libc::SIGKILL);
    }
}

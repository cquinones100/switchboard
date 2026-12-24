//! The program a headless Chrome is run from, so that yours still opens
//! while one runs.
//!
//! macOS takes an app started from the same bundle as the one asked for as
//! that app already running: with a headless Chrome run from
//! `/Applications/Google Chrome.app` and none of yours open, the Dock,
//! Spotlight and a link clicked in another app were all handed to the
//! headless one, which has no window to show. So on macOS it runs from a
//! copy of the whole app in `~/.cache/switchboard/chrome/`, cloned
//! copy-on-write (`platform::clone_tree`), which takes a moment and no space,
//! its files and signature as they were. A copy is kept under what tells one
//! install of the app from the next (`key`), so an update gets a new one, and
//! the old ones go once nothing runs from them. Where the app can't be cloned
//! (another volume, a filesystem without clones), the installed one is run.
//!
//! It is a copy, never a symlink: Chrome clears up a temporary copy of its
//! own app as it quits, and run through a link to the installed app it
//! deleted the installed app's program. An installed app that is itself a
//! link is followed to the real one before it is cloned, for the same reason.
//!
//! macOS lists an app it sees run among those it may open, and picks between
//! two of one identifier by which it listed first, so an update to yours
//! could leave the copy first and links opening in it. The copy is taken off
//! that list once it runs (`HeadlessApp`'s drop), which leaves it running,
//! and several times over the minute after, since macOS lists it on every
//! run, some seconds after it starts, by when whatever started it may have
//! closed (so a process of its own does it, `unlist_app_for_a_minute`).
//!
//! On Linux a program is run by its path alone, so it is run as it is.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::mux::procinfo;

/// A Chrome to run headless. Keep it until that Chrome has started, or
/// ended: dropping it takes its copy off macOS's list of apps.
pub struct HeadlessApp {
    pub program: PathBuf,
    copy: Option<Copied>,
}

impl HeadlessApp {
    /// What to run for the Chrome installed at `chrome`.
    pub fn of(chrome: &Path) -> HeadlessApp {
        let copied = super::os::APPS_RUN_ONCE
            .then(|| copy_in(&copies(), chrome))
            .flatten();
        match copied {
            Some(copied) => {
                // From now rather than once its Chrome has ended, since a
                // view closed while it draws ends without waiting for it.
                unlist_for_a_minute(&copied.app);
                HeadlessApp {
                    program: copied.program.clone(),
                    copy: Some(copied),
                }
            }
            None => HeadlessApp {
                program: chrome.to_path_buf(),
                copy: None,
            },
        }
    }
}

impl HeadlessApp {
    /// The copy's version, from its `Info.plist`: a new copy's first run,
    /// even one that only prints its version, waits several seconds on
    /// macOS assessing it.
    pub fn version(&self) -> Option<String> {
        version_of(&self.copy.as_ref()?.app)
    }
}

/// The version an app's `Info.plist` gives, where it is kept as XML.
fn version_of(app: &Path) -> Option<String> {
    let plist = std::fs::read_to_string(app.join("Contents/Info.plist")).ok()?;
    let (_, after) = plist.split_once("<key>CFBundleShortVersionString</key>")?;
    let (version, _) = after
        .trim_start()
        .strip_prefix("<string>")?
        .split_once("</string>")?;
    Some(version.to_string())
}

impl Drop for HeadlessApp {
    fn drop(&mut self) {
        if let Some(copy) = &self.copy {
            super::os::unlist_app(&copy.app);
        }
    }
}

/// A copy of an app, and the program in it.
struct Copied {
    app: PathBuf,
    program: PathBuf,
}

/// Has the copy taken off macOS's list over the next minute, by a process
/// this one's others share while it has most of the minute left.
fn unlist_for_a_minute(app: &Path) {
    static BEGAN: Mutex<Option<Instant>> = Mutex::new(None);
    let mut began = BEGAN.lock().unwrap_or_else(|e| e.into_inner());
    if began.is_none_or(|b| b.elapsed() > Duration::from_secs(20)) {
        super::os::unlist_app_for_a_minute(app);
        *began = Some(Instant::now());
    }
}

/// Where the copies are kept: in your cache, and a unit test's in the
/// temporary folder.
fn copies() -> PathBuf {
    if cfg!(test) {
        std::env::temp_dir().join("sb-chrome-copies")
    } else {
        crate::paths::cache_dir().join("chrome")
    }
}

/// The app `program` is in, by its real path, and the program's place in it.
fn app_of(program: &Path) -> Option<(PathBuf, PathBuf)> {
    let program = program.canonicalize().ok()?;
    let app = program
        .ancestors()
        .find(|a| a.extension().is_some_and(|e| e == "app"))?;
    let inside = program.strip_prefix(app).ok()?.to_path_buf();
    Some((app.to_path_buf(), inside))
}

/// What tells one install of the app from the next: which files its program
/// and its `Info.plist` are, and when they were written, both of which an
/// update replaces.
fn key(app: &Path, inside: &Path) -> Option<String> {
    let of = |file: PathBuf| {
        let m = std::fs::metadata(file).ok()?;
        Some(format!("{}-{}", m.ino(), m.mtime()))
    };
    Some(format!(
        "{}-{}",
        of(app.join(inside))?,
        of(app.join("Contents/Info.plist"))?
    ))
}

/// The copy in `dir` of the app `program` is in, made when there is none of
/// it as it is now.
fn copy_in(dir: &Path, program: &Path) -> Option<Copied> {
    static MADE: AtomicU64 = AtomicU64::new(0);
    let (app, inside) = app_of(program)?;
    let key = key(&app, &inside)?;
    let kept = dir.join(&key);
    let copy = kept.join(app.file_name()?);
    let copied = Copied {
        program: copy.join(&inside),
        app: copy,
    };
    if copied.program.is_file() {
        remove_unused(dir, &key);
        return Some(copied);
    }
    // One something else cleared part of, which a new one can't replace.
    let _ = std::fs::remove_dir_all(&kept);
    // Made beside its place and renamed into it, so none is ever run half
    // made, and of two made at once one is kept.
    let nth = MADE.fetch_add(1, Ordering::Relaxed);
    let new = dir.join(format!("{NEW}{}-{nth}", std::process::id()));
    std::fs::create_dir_all(&new).ok()?;
    let made = super::clone_tree(&app, &new.join(app.file_name()?)).is_ok()
        // Updated while it was cloned, so maybe half of each.
        && self::key(&app, &inside).as_ref() == Some(&key)
        && std::fs::rename(&new, &kept).is_ok();
    if !made {
        let _ = std::fs::remove_dir_all(&new);
    }
    if !copied.program.is_file() {
        return None;
    }
    remove_unused(dir, &key);
    Some(copied)
}

/// What the folder of a copy being made starts with, its maker's pid after.
const NEW: &str = ".new-";

/// Removes the copies in `dir` but `kept` that nothing runs from, and what a
/// process that ended left half made. With no other there, the usual case, it
/// looks at no process.
fn remove_unused(dir: &Path, kept: &str) {
    let others: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_name() != kept)
        .collect();
    if others.is_empty() {
        return;
    }
    let running: Vec<PathBuf> = procinfo::all_usage()
        .iter()
        .filter_map(|p| procinfo::args_of(p.pid)?.into_iter().next())
        .map(PathBuf::from)
        .collect();
    for entry in others {
        let name = entry.file_name().to_string_lossy().into_owned();
        let being_made = name
            .strip_prefix(NEW)
            .and_then(|n| n.split('-').next()?.parse().ok())
            .is_some_and(|pid| procinfo::started_at(pid).is_some());
        let in_use = running.iter().any(|r| r.starts_with(entry.path()));
        if !being_made && !in_use {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A folder of the test's own, removed with it, holding an app.
    struct Installed(PathBuf);

    impl Installed {
        fn new(name: &str) -> Installed {
            let dir =
                std::env::temp_dir().join(format!("sb-headless-app-{name}-{}", std::process::id()));
            let installed = Installed(dir.canonicalize().unwrap_or(dir));
            std::fs::create_dir_all(installed.app().join("Contents/MacOS")).unwrap();
            installed.install("one");
            installed
        }

        fn app(&self) -> PathBuf {
            self.0.join("Applications/Some Chrome.app")
        }

        fn program(&self) -> PathBuf {
            self.app().join("Contents/MacOS/Some Chrome")
        }

        /// The app as an update leaves it: new files in their places.
        fn install(&self, version: &str) {
            for file in [self.program(), self.app().join("Contents/Info.plist")] {
                let new = file.with_extension("new");
                std::fs::write(&new, version).unwrap();
                std::fs::rename(new, file).unwrap();
            }
        }

        fn copies(&self) -> PathBuf {
            self.0.join("copies")
        }

        /// The copy's program, or `None` where this volume can't clone.
        fn copied(&self) -> Option<PathBuf> {
            let copied = copy_in(&self.copies(), &self.program()).map(|c| c.program);
            assert!(copied.is_some() || !cfg!(target_os = "macos"));
            copied
        }
    }

    impl Drop for Installed {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_copy_is_kept_until_the_app_is_updated() {
        let chrome = Installed::new("kept");
        let Some(first) = chrome.copied() else { return };
        assert!(first.ends_with("Some Chrome.app/Contents/MacOS/Some Chrome"));
        assert!(first.starts_with(chrome.copies()));
        assert_eq!(chrome.copied().unwrap(), first);

        chrome.install("two");
        let second = chrome.copied().unwrap();
        assert_eq!(std::fs::read_to_string(&second).unwrap(), "two");
        assert!(!first.exists(), "nothing runs from the old copy");
        assert_eq!(std::fs::read_to_string(chrome.program()).unwrap(), "two");
    }

    #[test]
    fn leftovers_go_and_a_copy_partly_cleared_is_made_again() {
        let chrome = Installed::new("leftovers");
        let Some(program) = chrome.copied() else {
            return;
        };
        let old = chrome.copies().join("an-older-one");
        std::fs::create_dir(&old).unwrap();
        std::fs::remove_file(&program).unwrap();
        assert_eq!(chrome.copied().unwrap(), program);
        assert!(!old.exists());

        std::fs::create_dir(&old).unwrap();
        assert_eq!(chrome.copied().unwrap(), program);
        assert!(!old.exists(), "with no copy made either");
    }

    #[test]
    fn an_app_that_is_a_link_is_copied_not_linked() {
        let chrome = Installed::new("link");
        let link = chrome.0.join("Linked.app");
        std::os::unix::fs::symlink(chrome.app(), &link).unwrap();
        let program = link.join("Contents/MacOS/Some Chrome");
        let copied = copy_in(&chrome.copies(), &program);
        if copied.is_none() && !cfg!(target_os = "macos") {
            return;
        }
        let Copied { app, program } = copied.unwrap();
        assert!(app.symlink_metadata().unwrap().is_dir());
        std::fs::remove_file(program).unwrap();
        assert!(chrome.program().is_file());
    }

    #[test]
    fn the_version_is_read_from_the_app() {
        let chrome = Installed::new("version");
        assert_eq!(version_of(&chrome.app()), None);
        std::fs::write(
            chrome.app().join("Contents/Info.plist"),
            "<dict>\n\t<key>CFBundleShortVersionString</key>\n\t<string>159.0.8154.113</string>\n</dict>",
        )
        .unwrap();
        assert_eq!(version_of(&chrome.app()).unwrap(), "159.0.8154.113");
    }

    #[test]
    fn a_program_in_no_app_has_no_copy() {
        let chrome = Installed::new("bare");
        let program = chrome.0.join("google-chrome");
        std::fs::write(&program, "").unwrap();
        assert!(copy_in(&chrome.copies(), &program).is_none());
        assert!(!chrome.copies().exists());
    }
}

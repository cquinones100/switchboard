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
//! and a new copy again a little later, since macOS may list it only a
//! moment after its first run has started.
//!
//! On Linux a program is run by its path alone, so it is run as it is.

use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use crate::mux::procinfo;

/// How long after a new copy's first run it is taken off macOS's list again,
/// each wait after the one before.
const UNLISTED_AGAIN: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(12)];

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
            Some(copied) => HeadlessApp {
                program: copied.program.clone(),
                copy: Some(copied),
            },
            None => HeadlessApp {
                program: chrome.to_path_buf(),
                copy: None,
            },
        }
    }
}

impl Drop for HeadlessApp {
    fn drop(&mut self) {
        let Some(Copied { app, new, .. }) = self.copy.take() else {
            return;
        };
        super::os::unlist_app(&app);
        if new {
            std::thread::spawn(move || {
                for wait in UNLISTED_AGAIN {
                    std::thread::sleep(wait);
                    super::os::unlist_app(&app);
                }
            });
        }
    }
}

/// A copy of an app, the program in it, and whether it was made just now.
struct Copied {
    app: PathBuf,
    program: PathBuf,
    new: bool,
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
        new: false,
    };
    if copied.program.is_file() {
        return Some(copied);
    }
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
    if made {
        remove_unused(dir, &key);
    }
    Some(Copied {
        new: made,
        ..copied
    })
}

/// What the folder of a copy being made starts with, its maker's pid after.
const NEW: &str = ".new-";

/// Removes the copies in `dir` but `kept` that nothing runs from, and what a
/// process that ended left half made.
fn remove_unused(dir: &Path, kept: &str) {
    let running: Vec<PathBuf> = procinfo::all_usage()
        .iter()
        .filter_map(|p| procinfo::args_of(p.pid)?.into_iter().next())
        .map(PathBuf::from)
        .collect();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let being_made = name
            .strip_prefix(NEW)
            .and_then(|n| n.split('-').next()?.parse().ok())
            .is_some_and(|pid| procinfo::started_at(pid).is_some());
        let in_use = running.iter().any(|r| r.starts_with(entry.path()));
        if name != kept && !being_made && !in_use {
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
    fn an_app_that_is_a_link_is_copied_not_linked() {
        let chrome = Installed::new("link");
        let link = chrome.0.join("Linked.app");
        std::os::unix::fs::symlink(chrome.app(), &link).unwrap();
        let program = link.join("Contents/MacOS/Some Chrome");
        let Some(Copied { app, program, .. }) = copy_in(&chrome.copies(), &program) else {
            assert!(!cfg!(target_os = "macos"));
            return;
        };
        assert!(app.symlink_metadata().unwrap().is_dir());
        std::fs::remove_file(program).unwrap();
        assert!(chrome.program().is_file());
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

//! A tab's PR and ticket read again for the phone (boards 189 and 190): as
//! the phone opens either view, at most once a minute for each document
//! (`EVERY`), and at once on its ⋯ menu's "Read it again", through the
//! same read the view on the computer makes (`views::pr`, and
//! `tickets::Ticket::fetch` for an issue, a Linear ticket or a project),
//! its answer written to that view's cache file, so M-v and M-i open on it
//! too. A read is refused while its service is off in Settings
//! (`integrations::ensure_on`), and every request is counted as `net`
//! counts them. `Reads` keeps, by cache file, when each was last asked,
//! whether one runs and why the last one failed, which the view says in a
//! dim line under its header while it shows the copy it kept;
//! `shown::Reader` runs the reads off the server's task, for the phone and
//! the core protocol's frontends alike, and the view is sent again once one
//! answers.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::integrations::github::Repo;
use crate::settings::Key;
use crate::tickets::Ticket;
use crate::util;

/// The least time between two reads of one document as its view opens;
/// "Read it again" doesn't wait it out.
pub const EVERY: Duration = Duration::from_secs(60);

/// What the request audit names a PR read by its number for a front-end.
const SOURCE: &str = "front-end PR view";

/// What a view on the phone reads again, as its view on the computer
/// reads it.
#[derive(Clone, Debug)]
pub enum Doc {
    /// The PR of the branch checked out in a directory, as M-v reads it.
    Branch(PathBuf),
    /// A PR by its number, as M-v reads a tab's PR on another branch.
    Numbered(Repo, u64),
    Ticket(Ticket),
}

impl Doc {
    /// The file its view on the computer keeps the copy it last read in;
    /// a branch's reads git's files, so off the server's task.
    pub fn file(&self) -> Option<PathBuf> {
        match self {
            Doc::Branch(dir) => crate::views::pr::cache_file(dir),
            Doc::Numbered(repo, n) => Some(crate::views::pr::numbered_file(repo, *n)),
            Doc::Ticket(t) => Some(t.cache_file()),
        }
    }

    /// Why it isn't read again while its service is off in Settings, in
    /// the dim line's words; `None` while it is on.
    pub fn refused(&self) -> Option<String> {
        let (key, service) = match self {
            Doc::Ticket(t) => (t.source().setting(), t.source().name()),
            _ => (Key::GITHUB, "GitHub"),
        };
        crate::integrations::ensure_on(key, service)
            .err()
            .map(|_| format!("Not read again while {service} is off in Settings."))
    }

    /// It read from its service, or why it couldn't be.
    pub async fn fetch(&self) -> Result<Value, String> {
        match self {
            Doc::Branch(dir) => crate::views::pr::for_dir(dir).await,
            Doc::Numbered(repo, n) => crate::views::pr::by_number(repo, *n, SOURCE)
                .await
                .map_err(|e| format!("{e:#}")),
            Doc::Ticket(t) => t.fetch().await,
        }
    }
}

/// A read's copy written to its view's cache file, whole.
pub fn keep(file: &Path, copy: &Value) -> Result<(), String> {
    util::write_atomic(file, util::json_compact(copy))
        .map_err(|e| format!("Couldn't keep it in {}: {e}", file.display()))
}

/// When a view's copy was last read: its file's time, in milliseconds.
pub fn read_at(file: &Path) -> Option<i64> {
    let at = std::fs::metadata(file).and_then(|m| m.modified()).ok()?;
    let since = at.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(since.as_millis() as i64)
}

/// What the dim line says of a read that failed.
pub const FAILED: &str = "Couldn't read it again.";

#[derive(Clone, Debug, Default)]
struct Reading {
    asked: Option<Instant>,
    running: bool,
    /// Why the last read failed, until one answers.
    failed: Option<String>,
}

/// The phone's reads, by the cache file each writes.
#[derive(Debug, Default)]
pub struct Reads {
    by_file: HashMap<PathBuf, Reading>,
    /// Counted each time a read answers, which the phone's stream carries
    /// so a view open on the phone is asked for again.
    pub answered: u64,
}

impl Reads {
    /// Whether to read `file`'s document now: never while one runs, and
    /// otherwise on "Read it again" (`again`), or when none was asked
    /// within `EVERY`. A read started forgets why the last one failed.
    pub fn start(&mut self, file: &Path, again: bool, now: Instant) -> bool {
        let r = self.by_file.entry(file.to_path_buf()).or_default();
        let due = again || r.asked.is_none_or(|at| now.duration_since(at) >= EVERY);
        if r.running || !due {
            return false;
        }
        r.asked = Some(now);
        r.running = true;
        r.failed = None;
        true
    }

    /// A read answered: its copy kept, or why not.
    pub fn answer(&mut self, file: &Path, read: Result<(), String>) {
        let r = self.by_file.entry(file.to_path_buf()).or_default();
        r.running = false;
        r.failed = read.err().map(|why| {
            eprintln!(
                "switchboard server: the read of {} for a front-end failed: {why}",
                file.display()
            );
            FAILED.to_string()
        });
        self.answered += 1;
    }

    /// What a view says of its read: whether one runs, why the last one
    /// failed or, its service off now, why none is read (`refused`), and when
    /// its copy was last read (its file's time, in milliseconds).
    pub fn json(&self, file: &Path, refused: Option<String>) -> Value {
        let r = self.by_file.get(file).cloned().unwrap_or_default();
        json!({ "reading": r.running, "failed": refused.or(r.failed), "read_at": read_at(file) })
    }
}

/// What a view says of its read (`Reads::json`) when what it shows is the
/// lookups' rather than its file's copy: when they read it, where known, so
/// the dim line never gives the age of a copy that isn't shown, nor says
/// what is shown was never read.
pub fn from_lookups(again: &mut Value, at: Option<i64>) {
    if again.is_object() {
        again["read_at"] = json!(at);
        again["held"] = json!(true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file() -> PathBuf {
        PathBuf::from("/nowhere/ticket-view/ENG-42.json")
    }

    #[test]
    fn opening_a_view_twice_within_a_minute_reads_it_once() {
        let mut reads = Reads::default();
        let now = Instant::now();
        assert!(reads.start(&file(), false, now));
        reads.answer(&file(), Ok(()));
        assert!(!reads.start(&file(), false, now + Duration::from_secs(30)));
        assert!(reads.start(&file(), false, now + EVERY));
    }

    #[test]
    fn read_it_again_reads_at_once_but_never_beside_one_running() {
        let mut reads = Reads::default();
        let now = Instant::now();
        assert!(reads.start(&file(), false, now));
        assert!(!reads.start(&file(), true, now), "one runs already");
        reads.answer(&file(), Ok(()));
        assert!(reads.start(&file(), true, now + Duration::from_secs(1)));
    }

    #[test]
    fn a_failed_read_says_so_until_one_answers_and_each_answer_is_counted() {
        let mut reads = Reads::default();
        let now = Instant::now();
        reads.start(&file(), false, now);
        assert_eq!(reads.json(&file(), None)["reading"], true);
        reads.answer(&file(), Err("offline".into()));
        assert_eq!(reads.json(&file(), None)["failed"], FAILED);
        assert_eq!(reads.json(&file(), None)["reading"], false);
        assert_eq!(reads.answered, 1);
        reads.start(&file(), true, now);
        reads.answer(&file(), Ok(()));
        assert_eq!(reads.json(&file(), None)["failed"], Value::Null);
        assert_eq!(reads.answered, 2);
        // Its service off: why none is read, over what the last one said.
        let off = "Not read again while Linear is off in Settings.";
        assert_eq!(reads.json(&file(), Some(off.into()))["failed"], off);
    }

    #[test]
    fn a_reads_answer_is_kept_in_its_views_cache_file() {
        let dir = crate::mux::socket::testing::TempDir::new();
        let file = dir.path().join("ticket-view").join("project-P-ENG-4.json");
        let copy = json!({ "name": "Speed", "content": "Edited in Linear." });
        keep(&file, &copy).unwrap();
        assert_eq!(util::read_json(&file), Some(copy));
        let mut again = Reads::default().json(&file, None);
        assert!(again["read_at"].is_u64());
        from_lookups(&mut again, None);
        assert_eq!(
            (&again["read_at"], &again["held"]),
            (&Value::Null, &json!(true))
        );
    }
}

//! The thread that writes the layout's saves (src/mux/persist.rs), off the
//! server's task, since a file of a few megabytes of history mustn't hold up
//! a keystroke, and what it answered of each write: whether it landed, which
//! the tick takes in, so a save that failed is written again, and one that
//! failed or went unanswered for `STOPPED` is what the health light
//! (src/health.rs) names (`Saver::stopped`). Time is passed in, so the tests
//! can say what happens when.

use std::collections::VecDeque;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc as channel;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// How long a write may go unanswered before saving counts as stopped.
const STOPPED: Duration = Duration::from_secs(300);

/// How long a write may go unanswered before the health light names it:
/// `STOPPED`, or `SWITCHBOARD_SAVE_STOPPED_MS` in its place, which the tests
/// set.
pub fn stopped_after() -> Duration {
    std::env::var("SWITCHBOARD_SAVE_STOPPED_MS")
        .ok()
        .and_then(|ms| ms.trim().parse().ok())
        .map_or(STOPPED, Duration::from_millis)
}

/// A file to write, and who waits for it.
pub struct Job {
    pub dir: PathBuf,
    pub json: String,
    pub done: Option<channel::SyncSender<io::Result<()>>>,
}

/// What became of a write: it landed, or it failed, the first failure since
/// one last landed or not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    Landed,
    Failed { first: bool },
}

struct Writer {
    tx: channel::Sender<Job>,
    /// Whether each job landed, in the order they were sent.
    landed: channel::Receiver<bool>,
    thread: JoinHandle<()>,
}

/// The writer thread, started with the first write, and what it answered.
#[derive(Default)]
pub struct Saver {
    writer: Option<Writer>,
    /// When each write not yet answered was sent, the oldest first.
    unanswered: VecDeque<Instant>,
    /// When a write last landed, and when one first failed since then.
    landed_at: Option<Instant>,
    failed_at: Option<Instant>,
}

impl Saver {
    /// How long saving has been stopped, at `now`: since the last write
    /// that landed (or the first one sent, when none has), once a write
    /// failed or the oldest one unanswered was sent over `after` ago.
    pub fn stopped(&self, now: Instant, after: Duration) -> Option<Duration> {
        let oldest = self.unanswered.front().copied();
        let late = oldest.is_some_and(|at| now.saturating_duration_since(at) > after);
        if self.failed_at.is_none() && !late {
            return None;
        }
        let since = self.landed_at.or(self.failed_at).or(oldest)?;
        Some(now.saturating_duration_since(since))
    }

    /// Whether a write has landed since the server started, or
    /// `landed_before` said when one did.
    pub fn has_landed(&self) -> bool {
        self.landed_at.is_some()
    }

    /// Whether a write sent is still unanswered.
    pub fn pending(&self) -> bool {
        !self.unanswered.is_empty()
    }

    /// A write landed `age` before `now`: the save an earlier server left.
    pub fn landed_before(&mut self, age: Duration, now: Instant) {
        self.landed_at = now.checked_sub(age).or(Some(now));
    }

    /// Hands a file to the writer thread, started the first time; written
    /// here when no thread can be, giving what became of it then.
    pub fn send(&mut self, job: Job, now: Instant) -> Option<Answer> {
        if self.writer.is_none() {
            let (tx, rx) = channel::channel::<Job>();
            let (landed_tx, landed) = channel::channel::<bool>();
            let thread = std::thread::Builder::new()
                .name("layout writer".into())
                .spawn(move || {
                    for job in rx {
                        let _ = landed_tx.send(run_job(job));
                    }
                });
            if let Ok(thread) = thread {
                self.writer = Some(Writer { tx, landed, thread });
            }
        }
        self.unanswered.push_back(now);
        let inline = match &self.writer {
            Some(w) => w.tx.send(job).err().map(|channel::SendError(job)| job),
            None => Some(job),
        };
        let job = inline?;
        // A thread that ended took what it hadn't answered with it: those
        // writes failed, and only this one is waited on.
        if self.writer.take().is_some() && self.unanswered.len() > 1 {
            self.failed_at.get_or_insert(now);
        }
        self.unanswered.clear();
        self.unanswered.push_back(now);
        Some(self.answered(run_job(job), now))
    }

    /// What the writer thread said of the writes sent since last asked.
    pub fn answers(&mut self, now: Instant) -> Vec<Answer> {
        let landed: Vec<bool> = self
            .writer
            .as_ref()
            .map(|w| w.landed.try_iter().collect())
            .unwrap_or_default();
        landed.into_iter().map(|l| self.answered(l, now)).collect()
    }

    /// Ends the writer thread once what it was sent is written, giving its
    /// last answers; the next write starts it again.
    pub fn finish(&mut self, now: Instant) -> Vec<Answer> {
        let Some(w) = self.writer.take() else {
            return Vec::new();
        };
        drop(w.tx);
        let _ = w.thread.join();
        let landed: Vec<bool> = w.landed.try_iter().collect();
        landed.into_iter().map(|l| self.answered(l, now)).collect()
    }

    /// The oldest write unanswered landed or failed, at `now`.
    fn answered(&mut self, landed: bool, now: Instant) -> Answer {
        let sent = self.unanswered.pop_front();
        if landed {
            self.landed_at = Some(now);
            self.failed_at = None;
            return Answer::Landed;
        }
        let first = self.failed_at.is_none();
        // Stopped since it was sent, should none have landed.
        self.failed_at.get_or_insert(sent.unwrap_or(now));
        Answer::Failed { first }
    }
}

/// Writes a job's file, giving whether it landed.
fn run_job(job: Job) -> bool {
    let result = super::persist::write_file(&job.dir, &job.json);
    let landed = result.is_ok();
    // Said where it can be: server.log, on the disk that may be full.
    if let Err(e) = &result {
        let _ = writeln!(io::stderr(), "switchboard server: saving the layout: {e}");
    }
    if let Some(done) = job.done {
        let _ = done.send(result);
    }
    landed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saving_stops_on_a_failed_write_or_one_unanswered_too_long_until_one_lands() {
        let s = Duration::from_secs;
        let t0 = Instant::now();
        let limit = s(300);
        let mut saver = Saver::default();
        assert_eq!(saver.stopped(t0, limit), None, "nothing written");
        saver.unanswered.push_back(t0);
        assert_eq!(saver.answered(true, t0 + s(1)), Answer::Landed);
        // Newer writes sent while the oldest goes unanswered.
        saver.unanswered.push_back(t0 + s(60));
        saver.unanswered.push_back(t0 + s(120));
        assert_eq!(
            saver.stopped(t0 + s(360), limit),
            None,
            "five minutes not up"
        );
        assert_eq!(
            saver.stopped(t0 + s(421), limit),
            Some(s(420)),
            "counted from the last write that landed"
        );
        saver.answered(true, t0 + s(422));
        saver.answered(true, t0 + s(422));
        assert_eq!(saver.stopped(t0 + s(423), limit), None, "a save landed");
        // A failed write is said at once, the first of a run of them so.
        saver.unanswered.push_back(t0 + s(480));
        let failed = saver.answered(false, t0 + s(481));
        assert_eq!(failed, Answer::Failed { first: true });
        assert_eq!(saver.stopped(t0 + s(482), limit), Some(s(60)));
        saver.unanswered.push_back(t0 + s(485));
        let again = saver.answered(false, t0 + s(486));
        assert_eq!(again, Answer::Failed { first: false });
        saver.unanswered.push_back(t0 + s(490));
        saver.answered(true, t0 + s(491));
        assert_eq!(
            saver.stopped(t0 + s(492), limit),
            None,
            "the next one landed"
        );
    }
}

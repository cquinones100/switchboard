//! The diff's read stamp, as boards 211 and 212 draw it: when the change on
//! the screen was read (at opening and at each R) and HEAD's commit then,
//! at the right end of the footer, or of the row of buttons where that
//! takes its place, and "Out of date: now d4e5f6a · R reads it again" in
//! the warning tone in its place once the branch has moved on since.
//!
//! Whether it has is looked at on a thread of its own while the live diff
//! is open (`Watch`), never on the drawing path: HEAD read every few
//! seconds from git's own files (git is asked once a repository, for where
//! they are, and again only when the files don't say), so it starts no
//! process, and compared with the commit the shown change was read at, a
//! `Msg::Head` sent only when the answer changes, so a look that finds
//! nothing new leaves the screen and a mouse selection alone. Each read of
//! the change starts a new round of the watch, its messages numbered by it,
//! so one sent about the reading before is dropped.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use ratatui::style::Modifier;
use ratatui::text::Span;
use switchboard_ui::Theme;
use switchboard_ui::kit::Tone;

use super::{App, Mode, Msg, Telling};
use crate::git::{self, Read};
use crate::story;

/// How often HEAD is read while the diff is open.
const EVERY: Duration = Duration::from_secs(3);

/// What the watch compares HEAD with: the repository, the commit the shown
/// change was read at, and the round, a new one with each read.
type Target = (Option<(PathBuf, String)>, u64);

/// The thread looking at HEAD while the live diff is open, ended with it.
pub(super) struct Watch {
    target: Arc<Mutex<Target>>,
    stop: Arc<AtomicBool>,
}

impl Watch {
    pub(super) fn start(tx: Sender<Msg>) -> Watch {
        let target: Arc<Mutex<Target>> = Arc::default();
        let stop = Arc::new(AtomicBool::new(false));
        {
            let (target, stop) = (target.clone(), stop.clone());
            std::thread::spawn(move || {
                // The answer last sent, and the round it was for; the git
                // directory of the repository looked at.
                let mut said: (Option<String>, u64) = (None, 0);
                let mut git_dir: Option<(PathBuf, PathBuf)> = None;
                while !stop.load(Ordering::Relaxed) {
                    std::thread::sleep(EVERY);
                    let (read, round) = target.lock().unwrap_or_else(|e| e.into_inner()).clone();
                    let Some((top, commit)) = read else {
                        continue;
                    };
                    // A new read starts with the line cleared.
                    if said.1 != round {
                        said = (None, round);
                    }
                    if git_dir.as_ref().is_none_or(|(t, _)| *t != top) {
                        git_dir = git::facts(&top).ok().map(|f| (top.clone(), f.git_dir));
                    }
                    let from_files = git_dir.as_ref().and_then(|(_, d)| git::head_from_files(d));
                    let Some(head) = from_files.or_else(|| git::head(&top)) else {
                        continue;
                    };
                    let moved = (head != commit).then_some(head);
                    if moved != said.0 {
                        said.0 = moved.clone();
                        if tx.send(Msg::Head(round, moved)).is_err() {
                            break;
                        }
                    }
                }
            });
        }
        Watch { target, stop }
    }

    /// The change read at `commit` in `top`: round `round`.
    fn set(&self, top: PathBuf, commit: String, round: u64) {
        *self.target.lock().unwrap_or_else(|e| e.into_inner()) = (Some((top, commit)), round);
    }

    pub(super) fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl App {
    /// Looks at HEAD while the diff is open, from now on.
    pub(super) fn watch_head(&mut self) {
        self.watch = Some(Watch::start(self.tx.clone()));
        self.note_read();
    }

    /// The change on the screen read just now: its stamp, the out-of-date
    /// line cleared, and the watch comparing with its commit.
    pub(super) fn note_read(&mut self) {
        if self.in_history {
            return;
        }
        let Some(change) = &self.change else {
            return;
        };
        let read = Read::of(change);
        let top = change.top.clone();
        self.behind = None;
        self.watch_round += 1;
        if let Some(watch) = &self.watch {
            watch.set(top, read.commit.clone(), self.watch_round);
        }
        self.read = Some(read);
        self.look_for_runs();
    }

    /// What the watch found, for the round `round`: HEAD now when it is
    /// no longer the commit the change was read at.
    pub(super) fn head_moved(&mut self, round: u64, head: Option<String>) {
        if round == self.watch_round {
            self.behind = head;
            // When it runs says whether it was run at this commit.
            self.look_for_runs();
            self.relay();
        }
    }

    /// Whether R reads the change again from where the reader is: not
    /// under the cover, nor in the Story view's place while its story is
    /// told, nor while something typed into takes the key.
    fn r_reads(&self) -> bool {
        let telling = self.telling == Telling::Waiting
            && (self.cover.is_some() || (self.mode != Mode::Diff && !self.has_story_view()));
        !telling && !self.filtering && self.prompt.is_none() && !self.vim_waiting()
    }

    /// The read stamp, or the out-of-date line in its place, for the end of
    /// the footer or the row of buttons; none for a commit of the history
    /// (the live diff's own, shown again on return) or before a read.
    pub(super) fn stamp(&self, theme: &Theme) -> Vec<Span<'static>> {
        if self.in_history || self.history.is_some() || self.settings.is_some() {
            return Vec::new();
        }
        let Some(read) = &self.read else {
            return Vec::new();
        };
        let warn = Tone::Needs.style(theme);
        if let Some(now) = &self.behind {
            let mut spans = vec![
                Span::styled("Out of date: now ", warn),
                Span::styled(
                    story::short_commit(now).to_string(),
                    warn.add_modifier(Modifier::BOLD),
                ),
            ];
            if self.r_reads() {
                spans.extend([
                    Span::styled(" · ", warn),
                    Span::styled("R", Tone::Accent.style(theme).add_modifier(Modifier::BOLD)),
                    Span::styled(" reads it again", warn),
                ]);
            }
            return spans;
        }
        let (dim, text) = (Tone::Dim.style(theme), Tone::Text.style(theme));
        let mut spans = vec![
            Span::styled("read ", dim),
            Span::styled(story::said_at(read.at), text),
            Span::styled(" · ", dim),
            Span::styled(story::short_commit(&read.commit).to_string(), text),
        ];
        if read.uncommitted {
            spans.push(Span::styled(" + uncommitted", dim));
        }
        spans
    }
}

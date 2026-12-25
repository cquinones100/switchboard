//! The options of mission control's menus that ask at most a yes and then do
//! their work with nothing opened: a worktree or a closed tab let go, a
//! process ended, an invitation answered, something marked read. Mission
//! control asks in a box (`Server::in_place`); a client that draws the views
//! itself asks over the core protocol (src/mux/frontends/options.rs). Both
//! take the question from `in_place_question` and run `in_place_run`.

use std::path::PathBuf;

use super::choices::Do;
use super::serve::remove_one_worktree;
use super::{After, Mission, MissionEvent, MissionState, Ran};
use crate::mux::TabId;
use crate::mux::part::CtxExt as _;
use crate::mux::server::{ClientId, Event, Server};
use crate::paths;
use crate::ui::Confirm;

/// What one asks before it does anything, and a line for each thing it
/// would act on.
pub(crate) type Question = (String, Vec<String>);

/// What the busy box says while one works, its option's `label` where
/// nothing says it better.
fn busy_words(act: &Do, label: &str) -> String {
    match act {
        Do::StopSlot { command, .. } => {
            format!("Stopping {}", crate::slots::program_words(command))
        }
        Do::EndProcess { name, .. } => format!("Ending {name}"),
        Do::SlackReminderDone { .. } => "Marking it complete".into(),
        Do::RemoveWorktree(_) | Do::RemoveWorktrees(_) => "Working on it".into(),
        _ => label.to_string(),
    }
}

impl Server {
    /// Runs one from mission control, its question asked first.
    pub(super) fn in_place(&mut self, client: ClientId, act: Do, label: &str) {
        let chosen = self.clients.get(&client);
        let chosen = chosen.and_then(|c| c.overlays.find::<Mission>()?.chosen_item());
        let title = chosen.map(|i| i.title.clone()).unwrap_or_default();
        let busy = busy_words(&act, label);
        let question = self.in_place_question(&act, &title);
        let run = move |server: &mut Server, client: ClientId| {
            if let Ok(ran) = server.in_place_run(client, act) {
                server.mission_ran(client, &busy, ran);
            }
        };
        let Some((question, list)) = question else {
            return run(self, client);
        };
        let question = Confirm::new(question).list(list);
        self.ask(client, question, move |server, client, yes| {
            if yes {
                run(server, client);
            }
        });
    }

    /// What an option of the item titled `title` asks first; none for one
    /// done without asking.
    pub(crate) fn in_place_question(&self, act: &Do, title: &str) -> Option<Question> {
        Some(match act {
            Do::StopSlot { command, .. } => {
                let words = crate::slots::program_words(command);
                (format!("Stop {words}?"), Vec::new())
            }
            Do::EndProcess { tab, name, .. } => {
                let index = self.tab_number(*tab);
                (format!("End {name} in tab {index}?"), Vec::new())
            }
            // It changes your reminders in Slack.
            Do::SlackReminderDone { text, .. } => {
                let first = text.lines().find(|l| !l.trim().is_empty()).unwrap_or("");
                let quoted = format!("\"{}\"", crate::ui::draw::cut(first, 60));
                ("Mark this reminder complete in Slack?".into(), vec![quoted])
            }
            Do::RemoveClosed(_) => {
                let question = "Forget it? Its directory and session stay.";
                (question.into(), vec![title.to_string()])
            }
            Do::RemoveWorktree(dir) => {
                let question = "Remove this worktree? One with changes not committed is kept.";
                (question.into(), vec![paths::tilde(dir)])
            }
            Do::RemoveWorktrees(dirs) => {
                let n = dirs.len();
                let s = if n == 1 { "" } else { "s" };
                let question = format!(
                    "Remove {n} merged worktree{s}? One with changes not committed is kept."
                );
                (question, dirs.iter().map(paths::tilde).collect())
            }
            _ => return None,
        })
    }

    /// Does one, its question answered; any other option is handed back.
    pub(crate) fn in_place_run(&mut self, client: ClientId, act: Do) -> Result<Ran, Do> {
        let tx = self.answers(client);
        let after = move |after: After| {
            tx.send(Event::to::<MissionState>(MissionEvent::Done {
                client,
                busy: None,
                note: None,
                after: Some(after),
            }));
        };
        Ok(match act {
            Do::StopSlot { pid, command } => {
                let words = crate::slots::program_words(&command);
                // Only the command still reporting the same words: its own
                // process while it holds the slot, the stand-in while it
                // waits.
                let target = self
                    .part::<crate::slots::Board>()
                    .get(pid)
                    .filter(|u| u.command == command)
                    .map(|u| u.child.unwrap_or(u.pid));
                match target {
                    None => Ran::Said(format!("{words} had already ended.")),
                    Some(target) => off_task("stop it", move || stop_tree(target, &words)),
                }
            }
            Do::EndProcess { tab, pid, name } => {
                let panes = self.pids_in(tab);
                off_task("end it", move || end_process(&panes, pid, &name))
            }
            Do::MarkRead(id) => Ran::Later(Box::pin(async move {
                match crate::sources::inbox::mark_read(&id).await {
                    Ok(()) => {
                        after(After::DropInbox(id));
                        Ok(Some("Marked read.".into()))
                    }
                    Err(e) => Err(format!("Couldn't mark it read: {e:#}")),
                }
            })),
            // The connector takes several seconds.
            Do::Rsvp(event, answer) => Ran::Later(Box::pin(async move {
                let said = crate::day::calendar::rsvp(&event, answer).await;
                // One said to have failed may have been taken all the same.
                after(After::Answered(said.is_ok().then_some((event, answer))));
                said.map(Some)
            })),
            Do::SlackReminderDone { id, .. } => Ran::Later(Box::pin(async move {
                match crate::day::slack_user::complete(&id).await {
                    Ok(()) => {
                        after(After::SlackReminderDone(id));
                        Ok(Some("Marked complete in Slack.".into()))
                    }
                    Err(e) => Err(format!("Couldn't mark it complete: {e:#}")),
                }
            })),
            Do::RemoveClosed(key) => {
                self.with(|p: &mut crate::usage::Usage, ctx| p.remove_closed(ctx, &key));
                Ran::Said(String::new())
            }
            Do::RemoveWorktree(dir) => remove_worktrees(vec![dir], after),
            Do::RemoveWorktrees(dirs) => remove_worktrees(dirs, after),
            Do::Habit { id, outcome } => {
                match self
                    .with(|p: &mut crate::usage::Usage, ctx| p.habit_outcome(ctx, &id, outcome))
                {
                    Ok(said) => Ran::Said(said.unwrap_or_default()),
                    Err(e) => Ran::Failed(e),
                }
            }
            act => return Err(act),
        })
    }

    /// The processes a tab's panes run, parked ones too.
    fn pids_in(&self, tab: TabId) -> Vec<u32> {
        let panes = self.panes_with_parked(tab);
        let panes = panes.iter();
        panes
            .filter_map(|p| self.panes.get(p)?.pane.pid())
            .collect()
    }
}

/// Work that waits, whose words come once it ends.
fn off_task(what: &'static str, work: impl FnOnce() -> String + Send + 'static) -> Ran {
    Ran::Later(Box::pin(async move {
        let said = tokio::task::spawn_blocking(work).await;
        said.map(Some)
            .map_err(|e| format!("Couldn't {what}: {e:#}"))
    }))
}

fn remove_worktrees(dirs: Vec<PathBuf>, after: impl FnOnce(After) + Send + 'static) -> Ran {
    Ran::Later(Box::pin(async move {
        let removed = tokio::task::spawn_blocking(move || {
            let said: Vec<String> = dirs.iter().map(|d| remove_one_worktree(d)).collect();
            said.join(" ")
        });
        let said = removed.await.ok();
        after(After::Worktrees);
        Ok(said)
    }))
}

/// Stops a command of the queue for heavy work and everything it started (a
/// build script, a shell's jobs).
fn stop_tree(target: u32, words: &str) -> String {
    let list: Vec<(u32, u32)> = crate::mux::procinfo::all_usage()
        .iter()
        .map(|p| (p.pid, p.ppid))
        .collect();
    let mut tree = crate::slots::descendants(&list, target);
    tree.push(target);
    let ended = tree.into_iter().filter(|pid| terminate(*pid).is_ok());
    if ended.count() > 0 {
        format!("Stopped {words}.")
    } else {
        format!("{words} had already ended.")
    }
}

/// Ends a process, only while it is still the one offered.
fn end_process(panes: &[u32], pid: u32, name: &str) -> String {
    let list = crate::mux::procinfo::all_usage();
    if !crate::usage::resources::still_under(&list, panes, pid, name) {
        return format!("{name} had already ended.");
    }
    match terminate(pid) {
        Ok(()) => format!("Ended {name}."),
        Err(e) => format!("Couldn't end {name}: {e}"),
    }
}

fn terminate(pid: u32) -> std::io::Result<()> {
    let pid = libc::pid_t::try_from(pid).map_err(std::io::Error::other)?;
    // SAFETY: kill only sends a signal, to a process read just now to be the
    // one offered or under it.
    if unsafe { libc::kill(pid, libc::SIGTERM) } == 0 {
        Ok(())
    } else {
        Err(std::io::Error::last_os_error())
    }
}

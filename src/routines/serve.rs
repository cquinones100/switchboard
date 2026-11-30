//! The routines on the server: read from their folder as the server starts
//! and again when it changes, each run started on the tick once it is due
//! as a headless Claude (`headless::run`) off the server's task, opening no
//! tab, its answer recording how long it took, what it cost and the reply's
//! first line, or the tools it needed that its list doesn't allow. A run due
//! while the last one still goes is skipped. A run due while the computer
//! slept runs on waking when it is no more than `LATE_BY` late and the
//! routine says so, else it is recorded as missed. Nothing here waits or
//! starts a process on the server's task; the files are a routine's few
//! hundred bytes and a line a run.

use crate::settings::Key;
use std::path::PathBuf;

use serde_json::{Value, json};

use super::Routines;
use super::routine::{self, Routine, Run};
use super::schedule::{Schedule, clock_words};
use super::{Command, LATE_BY, Live, Outcome, RoutinesEvent, SLEPT_AFTER, WhenMissed, headless};
use crate::items::{Item, State as ItemState};
use crate::mux::TabId;
use crate::mux::part::{Ctx, CtxExt, Part};
use crate::mux::server::{ClientId, Opened};
use crate::ui::confirm::Confirm;
use crate::{settings, util, worktree};

/// What a run refused in someone else's PR says.
const UNTRUSTED: &str = "its directory holds someone else's PR, so it isn't run there";

/// How long (seconds) a run told to end has before it is ended at once.
const STOP_GRACE: i64 = 30;

/// A run skipped while its last one goes says.
const STILL_RUNNING: &str = "its last run was still running, so skipped";

/// A run's record, not yet started.
fn live(due: i64, late: bool, by_hand: bool) -> Live {
    Live {
        due,
        late,
        by_hand,
        started: 0,
        checking: false,
        pid: 0,
        born: 0,
        dir: String::new(),
        stopping: 0,
        collecting: false,
    }
}

/// A run that didn't happen, as its line keeps it.
fn not_run(due: i64, outcome: Outcome, words: impl Into<String>) -> Run {
    Run {
        due,
        ran: 0,
        tab: String::new(),
        secs: 0,
        cost: 0.0,
        outcome,
        words: words.into(),
    }
}

/// The last time `r` was due by `now`, from `due`, its first not yet
/// handled. A long gap is searched from two days back, where the most
/// frequent schedule (every minute) has under 3,000 runs to step through,
/// so however long the server was away it counts once and never loops long
/// on the server's task.
fn latest_due(r: &Routine, due: i64, now: i64, tz: &jiff::tz::TimeZone) -> i64 {
    let mut latest = due;
    if now - due > 2 * 86_400
        && let Some(n) = r
            .schedule
            .next_after(now - 2 * 86_400, tz)
            .filter(|n| *n <= now && *n > due)
    {
        latest = n;
    }
    for _ in 0..10_000 {
        match r.schedule.next_after(latest, tz) {
            Some(n) if n <= now => latest = n,
            _ => break,
        }
    }
    latest
}

/// The notifications' source.
pub const SOURCE: &str = "routines";

/// A routine's clock time as the runs say it: `8:45 AM`.
fn clock_at(at: i64) -> String {
    let z = jiff::Timestamp::from_second(at)
        .unwrap_or(jiff::Timestamp::UNIX_EPOCH)
        .to_zoned(jiff::tz::TimeZone::system());
    clock_words(z.hour() as u16 * 60 + z.minute() as u16)
}

impl Part for Routines {
    /// Its commands, for the palette and keys.json (`mux::keys::Action`).
    fn commands(&self) -> Vec<crate::mux::keys::Action> {
        crate::routines::Command::ALL
            .into_iter()
            .map(crate::mux::keys::Action::Routines)
            .collect()
    }

    fn run(
        &mut self,
        ctx: &mut dyn Ctx,
        client: crate::mux::server::ClientId,
        action: crate::mux::keys::Action,
        _pane: Option<crate::mux::PaneId>,
    ) {
        if let crate::mux::keys::Action::Routines(command) = action {
            self.command(ctx, client, command);
        }
    }

    fn name(&self) -> &'static str {
        "routines"
    }

    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        self.tick(ctx);
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<RoutinesEvent>() {
            self.event(ctx, *event);
        }
    }
}

impl Routines {
    /// Reads the routines again when their folder changed (or on the
    /// first look), with each one's runs of the last days.
    fn read(&mut self, ctx: &mut dyn Ctx) {
        let dir = routine::dir();
        if !self.read {
            let was = self.before_starters(ctx);
            let home = crate::paths::home();
            super::starters::make_once(&dir, &was, &home, &util::local_now());
        }
        let seen = routine::stamp(&dir);
        if self.read && seen == self.seen {
            return;
        }
        self.read = true;
        self.seen = seen;
        let was = std::mem::replace(&mut self.list, routine::load_all(&dir));
        // One moved to another directory by hand lets its session go, as
        // the box does, since `--resume` finds a session only where it was
        // made.
        let moved: Vec<Routine> = self
            .list
            .iter()
            .filter(|r| !r.session.is_empty())
            .filter(|r| was.iter().any(|w| w.id == r.id && w.dir != r.dir))
            .cloned()
            .collect();
        for mut r in moved {
            r.session.clear();
            self.save(ctx, &r);
        }
        // One whose schedule changed lets a run of the old one still
        // waiting on a busy tab go, as the box does; one under way, or
        // asked for by hand, stays.
        let rescheduled: Vec<String> = self
            .list
            .iter()
            .filter(|r| was.iter().any(|w| w.id == r.id && w.schedule != r.schedule))
            .map(|r| r.id.clone())
            .collect();
        for id in rescheduled {
            if self
                .live
                .get(&id)
                .is_some_and(|l| l.started == 0 && !l.by_hand)
            {
                self.live.remove(&id);
            }
        }
        let since = util::now_secs() - super::KEEP_DAYS * 86_400;
        self.runs = self
            .list
            .iter()
            .map(|r| (r.id.clone(), routine::read_runs(&dir, &r.id, since)))
            .collect();
        ctx.mission_changed();
    }

    /// What was on before the starter routines (`starters::Was`): the
    /// settings they replace, Fathom's connector, and the views' tabs the
    /// server kept.
    fn before_starters(&mut self, ctx: &mut dyn Ctx) -> super::starters::Was {
        let todo_hour = settings::cached(Key::TODO_NOTE_TIME)
            .map(|v| util::js_string(&v))
            .and_then(|v| v.parse::<u8>().ok())
            .filter(|h| (7..=11).contains(h))
            .unwrap_or(9);
        super::starters::Was {
            todo_note: settings::is_on(Key::TODO_NOTE),
            todo_hour,
            // Fathom seen working: its connector's last call, or a record of
            // the meetings the built-in notes wrote, which a last call that
            // failed doesn't undo.
            meeting_notes: settings::is_on(Key::MEETING_NOTES)
                && (crate::connector::connected("Fathom")
                    || crate::paths::state_dir().join("meetings.json").exists()),
            slack_tab: !settings::is_on(Key::SLACK_BACKGROUND)
                && settings::is_on(Key::VIEW_SLACK)
                && !Self::loop_tab_open(ctx, "Slack"),
            calendar_tab: settings::is_on(Key::VIEW_CALENDAR)
                && ctx.calendar_needs_tab()
                && !Self::loop_tab_open(ctx, "Calendar"),
        }
    }

    /// Whether a tab the server opened before the starters to keep a view
    /// (`@loop_tab`, named `name`) still runs Claude: its loop goes on, so the
    /// starter replacing it is made paused rather than run beside it.
    fn loop_tab_open(ctx: &dyn Ctx, name: &str) -> bool {
        ctx.sidebar_all_tabs().iter().any(|t| {
            ctx.tab(t.id)
                .is_some_and(|tab| tab.opts.get("@loop_tab").map(String::as_str) == Some("1"))
                && ctx.tab_own_name(t.id).unwrap_or(&t.name) == name
                && t.panes.iter().any(|p| ctx.runs_claude(*p))
        })
    }

    /// A routine written, the folder's time taken as read.
    fn save(&mut self, ctx: &mut dyn Ctx, r: &Routine) {
        let dir = routine::dir();
        if let Err(e) = routine::save(&dir, r) {
            eprintln!("routines: couldn't save {}: {e}", r.id);
        }
        match self.list.iter_mut().find(|x| x.id == r.id) {
            Some(x) => *x = r.clone(),
            None => self.list.push(r.clone()),
        }
        self.seen = routine::stamp(&dir);
        if self.said.contains_key(&r.id) {
            self.notices(ctx);
        }
        ctx.mission_changed();
    }

    /// The routines on the tick: read again when changed; each one due
    /// started, recorded as missed, or skipped while its last run goes.
    fn tick(&mut self, ctx: &mut dyn Ctx) {
        // A run under way is seen to its end, routines turned off or not.
        self.watch(ctx);
        if !settings::is_on(Key::ROUTINES) {
            return;
        }
        self.read(ctx);
        self.untab(ctx);
        let now = util::now_secs();
        // Ticks with a gap between them: the computer slept.
        if self.ticked == 0 || now - self.ticked > SLEPT_AFTER {
            self.awake_since = now;
        }
        self.ticked = now;
        let tz = jiff::tz::TimeZone::system();
        let routines = self.list.clone();
        for r in &routines {
            if r.paused {
                continue;
            }
            let Some(due) = r.next(&tz) else {
                continue;
            };
            if due > now {
                continue;
            }
            // The todo note's starter waits for you, as the note it writes
            // gathers what is there when you are, and runs on your return.
            if !self.live.contains_key(&r.id)
                && ctx.away()
                && super::starters::is_todo_note(&routine::dir(), r)
            {
                continue;
            }
            // The last time it was due, when it missed several.
            let latest = latest_due(r, due, now, &tz);
            let mut handled = r.clone();
            handled.handled = latest;
            self.save(ctx, &handled);
            if self.live.contains_key(&r.id) {
                self.record(ctx, &handled, not_run(latest, Outcome::Busy, STILL_RUNNING));
                continue;
            }
            if super::starters::done_today(&routine::dir(), r)
                || super::starters::from_another_day(&routine::dir(), r, latest, &tz)
            {
                continue;
            }
            let missed = latest < self.awake_since;
            if !missed {
                self.start(ctx, &handled, latest, false, false);
            } else if r.when_missed == WhenMissed::OnWaking && now - latest <= LATE_BY {
                self.start(ctx, &handled, latest, true, false);
            } else {
                let words = format!("asleep past {}, so skipped", clock_at(latest));
                self.record(ctx, &handled, not_run(latest, Outcome::Missed, words));
            }
        }
        // A run not started whose routine went is let go; one started is
        // watched to its end, its answer finding no routine.
        let list = &self.list;
        self.live
            .retain(|id, l| l.started > 0 || list.iter().any(|r| r.id == *id));
    }

    /// Takes off any tab what a build before runs were headless put there
    /// for the sidebar's "routine · next", which nothing keeps now.
    fn untab(&mut self, ctx: &mut dyn Ctx) {
        let marked: Vec<TabId> = ctx
            .tabs()
            .iter()
            .filter(|(_, t)| t.opts.contains_key(crate::tabs::ROUTINE_NEXT))
            .map(|(id, _)| *id)
            .collect();
        for tab in marked {
            ctx.set_tab_opt(tab, crate::tabs::ROUTINE_NEXT, None);
        }
    }

    /// Starts a run of `r` due at `due`, once its directory is found not
    /// to hold someone else's PR: by its path here, and by the mark in its
    /// worktree config off the task (`trust::is_untrusted` runs git).
    fn start(&mut self, ctx: &mut dyn Ctx, r: &Routine, due: i64, late: bool, by_hand: bool) {
        let dir = PathBuf::from(&r.dir);
        let in_review = crate::trust::in_review_dir(&dir)
            || dir
                .canonicalize()
                .is_ok_and(|real| crate::trust::in_review_dir(&real));
        if in_review {
            self.record(ctx, r, not_run(due, Outcome::Refused, UNTRUSTED));
            return;
        }
        if !dir.is_dir() {
            self.record(
                ctx,
                r,
                not_run(due, Outcome::Refused, format!("{} is gone", r.dir)),
            );
            return;
        }
        if tokio::runtime::Handle::try_current().is_err() {
            let untrusted = crate::trust::marked(&dir);
            self.checked(ctx, r, live(due, late, by_hand), untrusted);
            return;
        }
        let mut held = live(due, late, by_hand);
        held.checking = true;
        self.live.insert(r.id.clone(), held);
        let tx = ctx.queue();
        let id = r.id.clone();
        tokio::task::spawn_blocking(move || {
            let untrusted = crate::trust::marked(&dir);
            let _ = tx.send(crate::mux::server::Event::to::<Routines>(
                RoutinesEvent::Checked {
                    id,
                    dir: dir.to_string_lossy().into_owned(),
                    untrusted,
                },
            ));
        });
    }

    /// What was found or answered off the task.
    fn event(&mut self, ctx: &mut dyn Ctx, event: RoutinesEvent) {
        match event {
            RoutinesEvent::Checked { id, dir, untrusted } => {
                let Some(run) = self.live.remove(&id).filter(|l| l.checking) else {
                    return;
                };
                // Turned off meanwhile: no routine runs.
                if !settings::is_on(Key::ROUTINES) {
                    return;
                }
                let Some(r) = self.get(&id).cloned().filter(|r| !r.paused || run.by_hand) else {
                    return;
                };
                // Moved meanwhile: the new directory is checked in its turn.
                if r.dir != dir {
                    self.start(ctx, &r, run.due, run.late, run.by_hand);
                    return;
                }
                self.checked(ctx, &r, run, untrusted);
            }
            RoutinesEvent::Started { id, started, pid } => self.started(ctx, &id, started, pid),
            RoutinesEvent::Answered {
                id,
                started,
                answer,
            } => {
                let dir = self
                    .live
                    .get(&id)
                    .map(|l| l.dir.clone())
                    .unwrap_or_default();
                self.ran(ctx, &id, started, &dir, answer);
            }
        }
    }

    /// A run started as a headless Claude off the task, or refused when
    /// its directory turned out to hold someone else's PR.
    fn checked(&mut self, ctx: &mut dyn Ctx, r: &Routine, mut run: Live, untrusted: bool) {
        if untrusted {
            self.record(ctx, r, not_run(run.due, Outcome::Refused, UNTRUSTED));
            return;
        }
        let started = util::now_secs();
        run.checking = false;
        run.started = started;
        run.dir = r.dir.clone();
        self.live.insert(r.id.clone(), run);
        eprintln!("routines: {} runs in {}", r.id, r.dir);
        let (id, cwd, args, turn, name) = (
            r.id.clone(),
            r.dir.clone(),
            headless::args(r),
            r.turn(),
            r.name.clone(),
        );
        let start = move || headless::start(&routine::dir(), &id, &cwd, &args, &turn, &name);
        if tokio::runtime::Handle::try_current().is_err() {
            let pid = start();
            self.started(ctx, &r.id, started, pid);
            return;
        }
        let tx = ctx.queue();
        let id = r.id.clone();
        tokio::task::spawn_blocking(move || {
            let pid = start();
            let _ = tx.send(crate::mux::server::Event::to::<Routines>(
                RoutinesEvent::Started { id, started, pid },
            ));
        });
    }

    /// A run's Claude started: its process kept, in memory and in its
    /// `.live` file, for the tick to watch; or the run failed.
    fn started(&mut self, ctx: &mut dyn Ctx, id: &str, started: i64, pid: Result<u32, String>) {
        let gone = self.get(id).is_none();
        let Some(run) = self.live.get_mut(id).filter(|l| l.started == started) else {
            return;
        };
        // Its routine deleted meanwhile: ended, and watched until it has.
        if gone && let Ok(pid) = &pid {
            headless::stop(*pid, 0, false);
        }
        match pid {
            Ok(pid) => {
                run.pid = pid;
                run.born = headless::born_of(pid).unwrap_or(0);
                let kept = headless::Started {
                    pid,
                    born: run.born,
                    started,
                    due: run.due,
                    late: run.late,
                    dir: run.dir.clone(),
                };
                let [_, _, live] = headless::files(&routine::dir(), id);
                if let Err(e) = util::write_atomic(&live, util::json_compact(&json!(kept))) {
                    eprintln!("routines: couldn't keep the run of {id}: {e}");
                }
            }
            Err(why) => {
                let run = self.live.remove(id).expect("found above");
                if let Some(r) = self.get(id).cloned() {
                    self.record(ctx, &r, not_run(run.due, Outcome::Failed, why));
                }
            }
        }
    }

    /// The runs under way watched on the tick: one whose Claude ended
    /// recorded from its files, one going past `RUN_LIMIT` ended and
    /// recorded as failed. A server started again (or an upgrade's) takes
    /// up the runs the one before left going, from their `.live` files.
    fn watch(&mut self, ctx: &mut dyn Ctx) {
        let dir = routine::dir();
        if !self.taken_up {
            self.taken_up = true;
            for (id, kept) in headless::left_going(&dir) {
                eprintln!("routines: takes up the run of {id}, process {}", kept.pid);
                self.live.insert(
                    id,
                    Live {
                        due: kept.due,
                        late: kept.late,
                        by_hand: false,
                        started: kept.started,
                        checking: false,
                        pid: kept.pid,
                        born: kept.born,
                        dir: kept.dir,
                        stopping: 0,
                        collecting: false,
                    },
                );
            }
        }
        let now = util::now_secs();
        let going: Vec<(String, Live)> = self
            .live
            .iter()
            .filter(|(_, l)| l.pid > 0 && !l.collecting)
            .map(|(id, l)| (id.clone(), l.clone()))
            .collect();
        for (id, run) in going {
            if headless::ended(run.pid, run.born) {
                // Its files read off the task, of whatever size.
                let timed_out = run.stopping > 0;
                let collect = {
                    let (dir, id) = (dir.clone(), id.clone());
                    move || {
                        let answer = headless::answer(&dir, &id);
                        // One told to end ran out of time, whatever it printed.
                        if timed_out {
                            Err("no answer in 2 hours".to_string())
                        } else {
                            answer
                        }
                    }
                };
                if tokio::runtime::Handle::try_current().is_err() {
                    let answer = collect();
                    self.ran(ctx, &id, run.started, &run.dir, answer);
                    continue;
                }
                if let Some(l) = self.live.get_mut(&id) {
                    l.collecting = true;
                }
                let tx = ctx.queue();
                let (id, started) = (id.clone(), run.started);
                tokio::task::spawn_blocking(move || {
                    let answer = collect();
                    let _ = tx.send(crate::mux::server::Event::to::<Routines>(
                        RoutinesEvent::Answered {
                            id,
                            started,
                            answer,
                        },
                    ));
                });
            } else if run.stopping > 0 {
                // Still there half a minute after being told: ended at once.
                if now - run.stopping > STOP_GRACE {
                    headless::stop(run.pid, run.born, true);
                }
            } else if now - run.started > headless::RUN_LIMIT {
                headless::stop(run.pid, run.born, false);
                if let Some(l) = self.live.get_mut(&id) {
                    l.stopping = now;
                }
            }
        }
    }

    /// A run's answer recorded: its reply, or a failure naming the tools it
    /// needed, or why Claude gave none; its session kept for the next run.
    fn ran(
        &mut self,
        ctx: &mut dyn Ctx,
        id: &str,
        started: i64,
        dir: &str,
        answer: Result<headless::Reply, String>,
    ) {
        if !self.live.get(id).is_some_and(|l| l.started == started) {
            return;
        }
        let Some(run) = self.live.remove(id) else {
            return;
        };
        // Recorded below on this same turn of the server's, so a restart
        // finds either its files or its record.
        headless::clear(&routine::dir(), id);
        // As its file has it now, which may have changed while it ran
        // (routines off, so not read again); deleted meanwhile, nothing is
        // recorded.
        let Some(mut r) = routine::load_all(&routine::dir())
            .into_iter()
            .find(|r| r.id == id)
        else {
            return;
        };
        let was = r.clone();
        let (outcome, words, cost) = match answer {
            Ok(reply) => {
                // Kept only from the directory it is in now, the only one
                // `--resume` finds it from.
                if !reply.session.is_empty() && r.dir == dir {
                    r.session = reply.session.clone();
                    r.session_dir = r.dir.clone();
                }
                r.needs = reply.denied.clone();
                if !reply.denied.is_empty() {
                    let words = format!("needs {}", reply.denied.join(", "));
                    (Outcome::Failed, words, reply.cost)
                } else if reply.error {
                    let said = headless::first_line(&reply.text);
                    let words = if said.is_empty() {
                        "Claude's turn ended in an error".to_string()
                    } else {
                        said
                    };
                    (Outcome::Failed, words, reply.cost)
                } else {
                    let ran = if run.late {
                        Outcome::Late
                    } else {
                        Outcome::Ran
                    };
                    (ran, headless::first_line(&reply.text), reply.cost)
                }
            }
            Err(why) => {
                // A session Claude Code no longer has is let go, so the
                // next run starts one.
                if why.contains("No conversation found") {
                    r.session.clear();
                }
                (Outcome::Failed, why, 0.0)
            }
        };
        if r != was {
            self.save(ctx, &r);
        }
        let words = if run.late && outcome.ran() {
            format!("missed at {}, ran on waking · {words}", clock_at(run.due))
        } else {
            words
        };
        self.record(
            ctx,
            &r,
            Run {
                due: run.due,
                ran: started,
                tab: String::new(),
                secs: (util::now_secs() - started).max(0),
                cost: (cost * 100.0).round() / 100.0,
                outcome,
                words,
            },
        );
    }

    /// A run written to its routine's runs; one that failed or was skipped
    /// said once and kept in the notifications until put away.
    fn record(&mut self, ctx: &mut dyn Ctx, r: &Routine, run: Run) {
        eprintln!(
            "routines: {} {:?} (due {}): {}",
            r.id, run.outcome, run.due, run.words
        );
        if let Err(e) = routine::append_run(&routine::dir(), &r.id, &run) {
            eprintln!("routines: couldn't record a run of {}: {e}", r.id);
        }
        if !run.outcome.ran() {
            let needs = run.outcome == Outcome::Failed && !r.needs.is_empty();
            let detail = if needs {
                format!("couldn't run: it needs {}", r.needs.join(", "))
            } else {
                run.words.clone()
            };
            let client = ctx.latest_client();
            ctx.say(client, &format!("Routine {}: {detail}.", r.name));
            let mut item = Item::new(format!("routine:{}", r.id), format!("Routine {}", r.name));
            item.detail = detail;
            item.time = Some(run.at() * 1000);
            item.state = ItemState::Attention;
            item.data = json!({ "routine": r.id });
            self.said.insert(r.id.clone(), item);
            self.notices(ctx);
        }
        // Only the last `KEEP_DAYS` are kept, as a read keeps them.
        let since = util::now_secs() - super::KEEP_DAYS * 86_400;
        let runs = self.runs.entry(r.id.clone()).or_default();
        runs.push(run);
        runs.retain(|run| run.at() >= since);
        ctx.mission_changed();
    }

    /// The notifications of runs that failed or were skipped.
    /// Each carries what the routine's item in the view does now (whether it
    /// is paused, its session, the tools it needs), so its menu is that
    /// item's.
    fn notices(&mut self, ctx: &mut dyn Ctx) {
        let mut items: Vec<Item> = self.said.values().cloned().collect();
        for item in items.iter_mut() {
            let id = item.data["routine"].as_str().unwrap_or("").to_string();
            let r = self.get(&id);
            item.data["paused"] = json!(r.is_some_and(|r| r.paused));
            item.data["session"] = json!(r.is_some_and(|r| !r.resumable().is_empty()));
            item.data["needs"] = json!(r.map(|r| r.needs.clone()).unwrap_or_default());
        }
        items.sort_by_key(|i| std::cmp::Reverse(i.time));
        if ctx.notices().get(SOURCE).map(Vec::as_slice).unwrap_or(&[]) == items.as_slice() {
            return;
        }
        ctx.set_notices(SOURCE, items);
    }

    /// A routine's notification put away.
    pub fn dismiss(&mut self, ctx: &mut dyn Ctx, item: &Item) {
        let id = item
            .data
            .get("routine")
            .and_then(Value::as_str)
            .map(str::to_string)
            .or_else(|| item.id.strip_prefix("routine:").map(str::to_string));
        if let Some(id) = id {
            self.said.remove(&id);
        }
        self.notices(ctx);
    }

    // ── What you do with them ───────────────────────────────────────────────

    /// The palette's commands.
    pub fn command(&mut self, ctx: &mut dyn Ctx, client: ClientId, command: Command) {
        match command {
            Command::New => self.new_routine(ctx, client),
        }
    }

    /// Whether they are on, said when they aren't.
    fn on(&mut self, ctx: &mut dyn Ctx, client: ClientId) -> bool {
        if settings::is_on(Key::ROUTINES) {
            self.read(ctx);
            return true;
        }
        ctx.say(Some(client), "Routines are off in Settings.");
        false
    }

    /// The box for a new routine, in the directory of the pane in front.
    pub fn new_routine(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        if !self.on(ctx, client) {
            return;
        }
        let dir = ctx
            .current_pane(client)
            .and_then(|p| ctx.pane_dir(p))
            .map(|d| d.to_string_lossy().into_owned())
            .unwrap_or_default();
        let draft = super::form::Draft {
            dir,
            ..super::form::Draft::default()
        };
        self.form(ctx, client, None, draft, None);
    }

    /// The box for changing a routine.
    pub fn edit(&mut self, ctx: &mut dyn Ctx, client: ClientId, id: &str) {
        if !self.on(ctx, client) {
            return;
        }
        let Some(r) = self.get(id).cloned() else {
            return;
        };
        self.form(
            ctx,
            client,
            Some(r.id.clone()),
            super::form::Draft::of(&r),
            Some(r.schedule.clone()),
        );
    }

    fn form(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        id: Option<String>,
        draft: super::form::Draft,
        kept: Option<Schedule>,
    ) {
        let places = Self::places(ctx);
        let boxed = super::form::RoutineForm::new(id.is_some(), draft, places, kept);
        ctx.open(
            client,
            Box::new(boxed),
            Some(Box::new(move |ctx: &mut dyn Ctx, client, outcome| {
                let Some((index, draft)) = crate::ui::form::read::<super::form::Draft>(&outcome)
                else {
                    return;
                };
                ctx.with(|r: &mut Routines, ctx| {
                    r.saved(ctx, client, id.as_deref(), draft, index == 1)
                });
            })),
        );
    }

    /// The directories the box suggests: the tabs', in their order.
    fn places(ctx: &dyn Ctx) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for t in ctx.sidebar_all_tabs() {
            if let Some(d) = t.path.as_ref().map(|d| d.to_string_lossy().into_owned())
                && !out.contains(&d)
            {
                out.push(d);
            }
        }
        out
    }

    /// What the box gave, saved as a routine (a new one, or `id` changed),
    /// and run now when asked.
    fn saved(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        id: Option<&str>,
        draft: super::form::Draft,
        run_now: bool,
    ) {
        let now = util::local_now();
        let was = id.and_then(|id| self.get(id).cloned());
        // When left as it was keeps its schedule, rather than reading it
        // again against today.
        let kept = was
            .as_ref()
            .filter(|w| w.when.trim() == draft.when.trim())
            .map(|w| w.schedule.clone());
        let schedule = match kept.map_or_else(|| Schedule::parse(&draft.when, &now), Ok) {
            Ok(s) => s,
            Err(e) => {
                ctx.say(Some(client), &e);
                return;
            }
        };
        let typed = draft.dir.trim();
        let dir = match typed.strip_prefix('~') {
            Some(rest) if rest.is_empty() || rest.starts_with('/') => {
                crate::paths::home().join(rest.trim_start_matches('/'))
            }
            _ => PathBuf::from(typed),
        };
        if !dir.is_absolute() {
            ctx.say(
                Some(client),
                "A routine's directory is its whole path, or one from ~.",
            );
            return;
        }
        let r = Routine {
            id: was
                .as_ref()
                .map(|w| w.id.clone())
                .unwrap_or_else(|| routine::new_id(util::now_ms(), &self.list)),
            name: draft.name.trim().to_string(),
            dir: dir.to_string_lossy().into_owned(),
            when: draft.when.trim().to_string(),
            // A schedule changed counts from now, so it doesn't run at once
            // for the times it would have run before.
            handled: match &was {
                Some(w) if w.schedule == schedule => w.handled,
                _ => now.timestamp().as_second(),
            },
            schedule,
            when_missed: draft.when_missed,
            prompt: draft.prompt.trim_end().to_string(),
            model: draft.model.trim().to_string(),
            tools: draft
                .tools
                .iter()
                .map(|t| t.trim().to_string())
                .filter(|t| !t.is_empty())
                .collect(),
            // What its last run needed stays until a run needs nothing.
            needs: was.as_ref().map(|w| w.needs.clone()).unwrap_or_default(),
            paused: was.as_ref().is_some_and(|w| w.paused),
            // Kept with where it was made, `resumable` resuming it only there.
            session: was.as_ref().map(|w| w.session.clone()).unwrap_or_default(),
            session_dir: was
                .as_ref()
                .map(|w| w.session_dir.clone())
                .unwrap_or_default(),
        };
        self.save(ctx, &r);
        let tz = jiff::tz::TimeZone::system();
        let next = r
            .next(&tz)
            .map(|n| format!(" Next: {}.", crate::mission::remind::said(n)))
            .unwrap_or_default();
        let verb = if was.is_some() { "changed" } else { "made" };
        if run_now {
            if let Some(note) = self.run_now(ctx, client, &r.id) {
                ctx.mission_note(client, note.clone());
            }
        } else {
            ctx.mission_note(client, format!("Routine {} {verb}.{next}", r.name));
        }
    }

    /// r: a run now, whatever the schedule says, as the schedule's would.
    /// What it did, for mission control's footer.
    pub fn run_now(&mut self, ctx: &mut dyn Ctx, client: ClientId, id: &str) -> Option<String> {
        if !self.on(ctx, client) {
            return None;
        }
        let r = self.get(id).cloned()?;
        if self.live.contains_key(id) {
            return Some(format!("{} is running already.", r.name));
        }
        self.start(ctx, &r, util::now_secs(), false, true);
        Some(format!("Running {}.", r.name))
    }

    /// A run now of a starter routine, as its schedule would: the Slack view
    /// asking its routine to look. `None` when that starter was never made
    /// or is deleted; else whether a run started, none while routines are
    /// off, it is paused or a run of it is under way.
    pub(crate) fn run_starter(
        &mut self,
        ctx: &mut dyn Ctx,
        kind: super::starters::Kind,
    ) -> Option<bool> {
        self.read(ctx);
        let id = super::starters::id_of(&routine::dir(), kind)?;
        let r = self.get(&id).cloned()?;
        if !settings::is_on(Key::ROUTINES) || r.paused || self.live.contains_key(&r.id) {
            return Some(false);
        }
        self.start(ctx, &r, util::now_secs(), false, false);
        Some(true)
    }

    /// p: paused, or resumed counting from now, so it doesn't run at once
    /// for the times it would have run meanwhile.
    /// What it did, for mission control's footer.
    /// `to` pauses (`Some(true)`) or resumes it, as a menu chosen from
    /// says whatever it was meanwhile; `None` turns it over (p).
    pub fn pause(&mut self, ctx: &mut dyn Ctx, id: &str, to: Option<bool>) -> Option<String> {
        let mut r = self.get(id).cloned()?;
        let paused = to.unwrap_or(!r.paused);
        if paused == r.paused {
            let words = if paused { "paused" } else { "running" };
            return Some(format!("Routine {} is {words} already.", r.name));
        }
        r.paused = paused;
        if !r.paused {
            r.handled = r.handled.max(util::now_secs());
        }
        self.save(ctx, &r);
        let words = if r.paused { "paused" } else { "resumed" };
        Some(format!("Routine {} {words}.", r.name))
    }

    /// x: taken away after asking, its sessions kept in Claude Code.
    pub fn delete(&mut self, ctx: &mut dyn Ctx, client: ClientId, id: &str) {
        let Some(r) = self.get(id).cloned() else {
            return;
        };
        let question = Confirm::new(format!("Delete the routine {}?", r.name));
        let id = id.to_string();
        ctx.ask(client, question, move |ctx, client, yes| {
            if !yes {
                return;
            }
            routine::remove(&routine::dir(), &id);
            let routines = ctx.part_mut::<Routines>();
            routines.list.retain(|r| r.id != id);
            routines.runs.remove(&id);
            // A run under way is ended, and watched until it has, so its
            // process is reaped and its files go; one not started goes.
            match routines.live.get_mut(&id) {
                Some(l) if l.started > 0 => {
                    if l.pid > 0 {
                        headless::stop(l.pid, l.born, false);
                        l.stopping = util::now_secs();
                    }
                }
                Some(_) => {
                    routines.live.remove(&id);
                }
                None => {}
            }
            routines.said.remove(&id);
            routines.seen = routine::stamp(&routine::dir());
            ctx.with(|routines: &mut Routines, ctx| routines.notices(ctx));
            ctx.mission_changed();
            ctx.say(Some(client), &format!("Routine {} deleted.", r.name));
        });
    }

    /// o: its last session opened in a new tab in its directory, `claude
    /// --resume`, to read the run or carry on from it.
    pub fn open_session(&mut self, ctx: &mut dyn Ctx, client: ClientId, id: &str) {
        let Some(r) = self.get(id).cloned() else {
            return;
        };
        let session = r.resumable().to_string();
        if session.is_empty() {
            ctx.say(
                Some(client),
                &format!("{} has no session yet: its first run makes one.", r.name),
            );
            return;
        }
        let Some(name) = ctx.clients().get(&client).map(|c| c.session.clone()) else {
            return;
        };
        let command = worktree::tab_command(
            "claude \"$@\"",
            "claude",
            &["--resume".to_string(), session],
        );
        match ctx.new_tab(
            &name,
            Some(PathBuf::from(&r.dir)),
            Some(command),
            Some(r.name.clone()),
            Opened::Front,
        ) {
            Ok((tab, _)) => ctx.mission_go(client, tab),
            Err(e) => ctx.say(Some(client), &format!("Couldn't open its session: {e}")),
        }
    }

    /// Allow what its last run needed: the rules added to its own, and a
    /// run now. What it did, for mission control's footer. Asks first,
    /// listing every rule whole, since the menu may name them cut short;
    /// warning when that would leave it reading Slack or Fathom, where
    /// anyone's message could ask its Claude for a call, and writing with a
    /// whole tool (`headless::asks_before_allowing`); its answer said in
    /// the footer.
    pub fn allow_needed(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        id: &str,
    ) -> Option<String> {
        let mut r = self.get(id).cloned()?;
        if r.needs.is_empty() {
            return self.run_now(ctx, client, id);
        }
        // A few at a time, as a run keeps them, the rest asked for once
        // these are allowed (a routine an older version saved kept more).
        r.needs.truncate(headless::MOST_NEEDED);
        // Lines short enough for an 80-column screen, since a box cuts
        // what is past its edge, and few enough for 24 rows: the name, the
        // warning's four, three rules of three lines each
        // (`headless::MOST_NEEDED`) and the box's own four.
        let mut lines: Vec<String> = vec![format!("For {}:", r.name)];
        if headless::asks_before_allowing(&r) {
            lines.extend(
                [
                    "It would read Slack or Fathom, where anyone's",
                    "message could ask it for a call, and change",
                    "things with a whole tool.",
                    "",
                ]
                .map(String::from),
            );
        }
        lines.extend(r.needs.iter().flat_map(|n| headless::in_full(n)));
        let question = Confirm::new("Allow these for every run?").list(lines);
        let id = id.to_string();
        let shown = r.needs.clone();
        ctx.ask(client, question, move |ctx, client, yes| {
            if !yes {
                return;
            }
            // A run while it was asked may have needed something else,
            // which yes never saw.
            let now = ctx.part::<Routines>().get(&id).map(|r| r.needs.clone());
            if !now.is_some_and(|n| n.starts_with(&shown)) {
                let note =
                    "Its last run needed something else meanwhile: open its menu again to see it.";
                ctx.mission_note(client, note.into());
                return;
            }
            if let Some(note) =
                ctx.with(|r: &mut Routines, ctx| r.allow_now(ctx, client, &id, &shown))
            {
                ctx.mission_note(client, note);
            }
        });
        None
    }

    /// `needs`, as the question showed them, added to its rules and taken
    /// from what it needs, and a run now.
    fn allow_now(
        &mut self,
        ctx: &mut dyn Ctx,
        client: ClientId,
        id: &str,
        needs: &[String],
    ) -> Option<String> {
        let mut r = self.get(id).cloned()?;
        r.needs.retain(|n| !needs.contains(n));
        for tool in needs {
            if !r.tools.contains(tool) {
                r.tools.push(tool.clone());
            }
        }
        self.save(ctx, &r);
        self.said.remove(id);
        self.notices(ctx);
        let ran = self.run_now(ctx, client, id);
        Some(format!(
            "{} may use {} now. {}",
            r.name,
            needs
                .iter()
                .map(|n| headless::allowing(n))
                .collect::<Vec<_>>()
                .join(", "),
            ran.unwrap_or_default()
        ))
    }

    /// The Routines view's items, from what the server holds.
    pub fn items(&self) -> Vec<Item> {
        let now = util::local_now();
        let facts = super::view::Facts {
            now,
            live: &self.live,
            runs: &self.runs,
        };
        super::view::items(&self.list, &facts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routines::schedule::{Days, Schedule};

    #[test]
    fn a_long_gap_counts_once_at_its_last_run() {
        // Every 15 minutes, due on the quarter hour.
        let tz = jiff::tz::TimeZone::UTC;
        let mut r = crate::routines::view::tests_routine();
        r.schedule = Schedule::Every {
            minutes: 15,
            days: Days::ALL,
            from: 0,
            to: 24 * 60 - 1,
        };
        let due = 1_700_000_100;
        let now = due + 14 * 86_400 + 30;
        assert_eq!(latest_due(&r, due, now, &tz), due + 14 * 86_400);
    }
}

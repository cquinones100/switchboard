//! The server's side of the phone app: `watch` (every Claude tab's state
//! and last turn, streamed as a line of JSON each time they change) and
//! `phone-pair`, the pictures a tab's Claude showed with `look` kept for
//! the phone, and, after the server takes over from another build, the
//! phone app started again in its tab on this one (`Phone::after_upgrade`),
//! since a program a pane runs keeps the build it started with. What the
//! phone does to a tab (`prompt`, `answer`, `stop`, `remind`, `pin`,
//! `kill-tab -s`) is the remote front-end protocol's, src/remote/serve.rs.
//! `watch` lists Claude tabs alone.
//!
//! `watch` keeps its connection: the server takes the stream back from
//! the command's task (`Answer::Keep`) and writes `Output` frames to it,
//! one JSON line each, until the phone hangs up. What it sends is worked
//! out a moment after anything happens (`SETTLE`), at most that often, and
//! sent only when it differs from the last, so a burst of hooks costs one.

use crate::settings::Key;
use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::AsyncWriteExt;
use tokio::sync::{mpsc, oneshot};

use crate::mission::remind;
use crate::mux::part::{Ctx, Part, To};
use crate::mux::proto::{self, ServerMsg};
use crate::mux::server::{Answer, Reply};
use crate::mux::upgrade::Handover;
use crate::mux::{PaneId, TabId};
use crate::remote::serve::{dialog_json, prompt_json};
use crate::sidebar::model::Rules;
use crate::{settings, util};

use crate::tabs::prs::TabPr;

use super::{cli, drawer, images, looks, tab_reads, tab_views};

/// How long after a change `watch` waits before it sends, so a burst of
/// changes goes as one.
const SETTLE: Duration = Duration::from_millis(250);

/// The phone's watchers and what they were last sent, and the pictures
/// each Claude pane's Claude showed with `look` (`looks`), the newest
/// `looks::MOST`, handed over to a new build with the panes.
#[derive(Default)]
pub struct Phone {
    watchers: Vec<mpsc::UnboundedSender<String>>,
    last: String,
    due: bool,
    pub looks: HashMap<PaneId, Vec<looks::Kept>>,
    /// The views the stream last carried and when they were worked out
    /// (`phone_views`).
    views: Option<(std::time::Instant, Value)>,
    /// The reads of a tab's PR and ticket again for the phone, shared with
    /// the work off the task that starts and answers them.
    reads: std::sync::Arc<std::sync::Mutex<tab_reads::Reads>>,
}

#[derive(Debug)]
pub enum PhoneEvent {
    /// Send the watchers what changed.
    Publish,
    /// A tab's Claude showed pictures with `look`, copied for the phone.
    Looked { pane: PaneId, kept: looks::Kept },
    /// The app an older build ran has exited: its tab's pane starts it
    /// again on this one.
    OldExited { pane: PaneId, old: i64 },
    /// Whether the app started again on this build still runs at `until`:
    /// its lock is written before it fetches its certificate and binds its
    /// port, so one that stops once it was `seen` failed to start too.
    Restarting {
        old: i64,
        seen: bool,
        until: std::time::Instant,
    },
    /// An option the phone ran whose work off the task is done: the
    /// server finishes it and answers the phone (`phone_finished`).
    Finished(super::mission::Finished),
    /// A read of a tab's PR or ticket again answered: the views open on
    /// the phone are asked for again.
    TabRead,
}

/// How long the app an older build ran has to stop after it is asked
/// before it is killed, and how long the one started in its place has to
/// be running (not stopped after writing its lock) before it counts as
/// started; the screen says so when it isn't.
const STOPPING: Duration = Duration::from_secs(10);
const STARTING: Duration = Duration::from_secs(15);

/// The reminder box's times with the clock time each means at `now`, as
/// the phone's reminder sheet lists them.
pub fn remind_times(now: &jiff::Zoned) -> Vec<Value> {
    remind::CHOICES
        .iter()
        .map(|label| {
            let clock = remind::when(label, now)
                .map(|at| remind::clock_of(at, now))
                .unwrap_or_default();
            json!({ "label": label, "clock": clock })
        })
        .collect()
}

/// The tool call a working pane is on, as the phone's working line names
/// it: its tool, its argument's first line (a command, a path, a pattern)
/// and when it started, in seconds.
fn doing_json(doing: &crate::agent::Doing) -> Value {
    json!({
        "tool": doing.tool,
        "arg": doing.arg.lines().next().unwrap_or(""),
        "since": doing.since,
    })
}

/// M-p's "Open the phone app in its own tab", "Stop the phone app" and
/// "Send a test notification to my phone": `switchboard phone start`,
/// `stop` or `test`, which say what came of it in a box, run off the
/// server's task as the Slack relay's are.
pub fn app(command: &str) {
    let Ok(exe) = std::env::current_exe() else {
        return;
    };
    if tokio::runtime::Handle::try_current().is_err() {
        return;
    }
    let spawned = tokio::process::Command::new(exe)
        .args(["phone", command, "--say"])
        .env("SWITCHBOARD", crate::mux::socket::socket_path())
        .env_remove("SWITCHBOARD_PANE")
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
    if let Ok(mut child) = spawned {
        tokio::spawn(async move {
            let _ = child.wait().await;
        });
    }
}

/// `phone-pair`: a box asking you to type the code `device` shows
/// (board 168), over the screen of the client used last. A typed code
/// rather than a yes, so a stray Enter pairs nothing: Enter with the
/// right code pairs it, Esc refuses it.
pub(crate) fn pair_ask(ctx: &mut dyn Ctx, device: &str) -> Result<Reply, String> {
    let client = ctx
        .latest_client()
        .ok_or("no workspace is attached to ask in; run switchboard phone pair <code>")?;
    let ask = crate::mission::ask::Ask::new(
        "Pair a phone?",
        format!(
            "{device}, signed in to Tailscale as you, wants to answer, message, set reminders on, pin, stop and close your Claude tabs from the phone app. Type the code it shows (Esc refuses):"
        ),
    );
    ctx.open(
        client,
        Box::new(ask),
        Some(Box::new(move |ctx: &mut dyn Ctx, client, outcome| {
            let said = match outcome {
                crate::ui::Outcome::Picked(p) => {
                    crate::phone::pairing::approve(&p.value, util::now_ms()).words()
                }
                _ => {
                    crate::phone::pairing::cancel();
                    "Refused the phone.".into()
                }
            };
            ctx.say(Some(client), &said);
        })),
    );
    Ok(Reply::ok(""))
}

/// Whether the phone shows a tab's views: within mission control's on
/// the phone, while both settings are on.
fn tab_views_on() -> bool {
    settings::is_on(Key::PHONE_VIEWS) && settings::is_on(Key::PHONE_TAB_VIEWS)
}

impl Part for Phone {
    fn name(&self) -> &'static str {
        "phone"
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<PhoneEvent>() {
            self.event(ctx, *event);
        }
    }

    /// The pictures each Claude pane's Claude showed with `look`.
    fn hand_over(&self, handover: &mut Handover) {
        handover.phone_looks = self
            .looks
            .iter()
            .map(|(pane, kept)| (*pane, kept.clone()))
            .collect();
    }

    fn take_up(&mut self, ctx: &mut dyn Ctx, handover: &Handover) {
        for (id, kept) in &handover.phone_looks {
            if ctx.pane(*id).is_some() {
                self.looks.insert(*id, kept.clone());
            }
        }
    }

    fn pane_closed(&mut self, pane: PaneId) {
        self.looks.remove(&pane);
    }

    /// Something happened: while anyone watches, what they see is worked
    /// out again once things settle.
    fn changed(&mut self, ctx: &mut dyn Ctx) {
        if self.watchers.is_empty() || self.due {
            return;
        }
        self.due = true;
        ctx.send_later(SETTLE, To::<Phone>::event(PhoneEvent::Publish));
    }

    fn manifest() -> switchboard_plugin_api::Manifest {
        super::manifest()
    }

    /// Runs `switchboard phone`'s subcommand for the command.
    fn run(
        &mut self,
        _: &mut dyn Ctx,
        _: crate::mux::server::ClientId,
        name: &str,
        _: Option<PaneId>,
    ) {
        use super::commands::*;
        match name {
            PHONE_APP => app("start"),
            STOP_PHONE_APP => app("stop"),
            TEST_PHONE_PUSH => app("test"),
            _ => {}
        }
    }
}

impl Phone {
    /// `look`'s pictures for the phone (`looks`): with Settings' "Phone
    /// app" and `phone_look_pictures` on, in a tab whose Claude has a
    /// transcript, the pictures the phone can draw among `files` copied
    /// into its images folder off the server's task (none from a PR's
    /// untrusted worktree), and kept on the tab's Claude pane.
    pub(crate) fn look(ctx: &dyn Ctx, tab: Option<TabId>, files: Vec<PathBuf>, before_after: bool) {
        if !settings::is_on(Key::PHONE) || !settings::is_on(Key::PHONE_LOOK_PICTURES) {
            return;
        }
        let Some(pane) = tab.and_then(|t| ctx.tab_claude_pane(t)) else {
            return;
        };
        let Some(transcript) = ctx
            .sidebar_row(pane)
            .filter(|r| r.claude)
            .and_then(|r| r.transcript.clone())
        else {
            return;
        };
        let number = tab.map_or(0, |t| ctx.tab_number(t));
        let at = util::now_ms();
        let tx = ctx.to::<Phone>();
        tokio::task::spawn_blocking(move || {
            let files: Vec<PathBuf> = files
                .into_iter()
                .filter(|f| !f.parent().is_some_and(crate::trust::is_untrusted))
                .collect();
            if let Some(look) = looks::copy(&images::dir(), &files, number, before_after, at) {
                let kept = looks::Kept { transcript, look };
                tx.send(PhoneEvent::Looked { pane, kept });
            }
        });
    }

    /// `watch`: the connection kept, sent the Claude tabs now and each time
    /// they change.
    pub(crate) fn watch(&mut self, ctx: &mut dyn Ctx, reply: oneshot::Sender<Answer>) {
        let (give, given) = oneshot::channel();
        if reply.send(Answer::Keep(give)).is_err() {
            return;
        }
        let (tx, mut rx) = mpsc::unbounded_channel::<String>();
        let views = self.views(ctx);
        let _ = tx.send(Self::snapshot(self, ctx, views).to_string());
        self.watchers.push(tx);
        tokio::spawn(async move {
            let Ok(stream) = given.await else {
                return;
            };
            let (_read, mut write) = stream.into_split();
            while let Some(line) = rx.recv().await {
                let frame = proto::encode_server(&ServerMsg::Output(format!("{line}\n").into()));
                if write.write_all(&frame).await.is_err() {
                    break;
                }
            }
        });
    }

    /// The views the phone's stream carries, worked out again at most
    /// every `VIEWS_EVERY` (src/phone/mission.rs); `None` while Settings'
    /// `phone_views` is off.
    fn views(&mut self, ctx: &mut dyn Ctx) -> Option<Value> {
        if let Some((at, kept)) = &self.views
            && at.elapsed() < super::mission::VIEWS_EVERY
            && settings::is_on(Key::PHONE_VIEWS)
        {
            return Some(kept.clone());
        }
        let value = ctx.phone_views_now()?;
        self.views = Some((std::time::Instant::now(), value.clone()));
        Some(value)
    }

    /// After taking over from another build (`upgrade::adopt`): the phone
    /// app running in its own tab from a binary other than this server's
    /// is asked to stop, and once it has exited (killed if it hasn't within
    /// `STOPPING`, so its port and lock are free), its pane runs it again
    /// from this one. One outside its tab, or with Settings' "Phone app"
    /// off, is left as it is.
    pub(crate) fn after_upgrade(ctx: &mut dyn Ctx) {
        if !settings::is_on(Key::PHONE) {
            return;
        }
        let Some(app) = cli::running_app() else {
            return;
        };
        if app.build == cli::build_of_self() {
            return;
        }
        let Some(pane) = Self::app_pane(ctx, app.pid) else {
            return;
        };
        if tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let tx = ctx.to::<Phone>();
        let old = app.pid;
        tokio::spawn(async move {
            let pid = old as libc::pid_t;
            // SAFETY: a signal to the process the lock names, alive as
            // just checked.
            unsafe { libc::kill(pid, libc::SIGTERM) };
            let deadline = tokio::time::Instant::now() + STOPPING;
            while util::is_alive(old) {
                if tokio::time::Instant::now() >= deadline {
                    // SAFETY: as above; it didn't stop when asked.
                    unsafe { libc::kill(pid, libc::SIGKILL) };
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            tx.send(PhoneEvent::OldExited { pane, old });
        });
    }

    /// The pane of a tab marked as the phone app's whose program, or one in
    /// front in it, is `pid`.
    fn app_pane(ctx: &dyn Ctx, pid: i64) -> Option<PaneId> {
        let pid = u32::try_from(pid).ok()?;
        ctx.panes()
            .iter()
            .filter(|(_, slot)| slot.opts.get(cli::MARK).is_some_and(|v| v == "1"))
            .filter(|(_, slot)| ctx.tab(slot.tab).is_some())
            .find(|(_, slot)| {
                slot.pane.pid() == Some(pid) || slot.pane.foreground_pids().contains(&pid)
            })
            .map(|(id, _)| *id)
    }

    fn event(&mut self, ctx: &mut dyn Ctx, event: PhoneEvent) {
        match event {
            PhoneEvent::Looked { pane, kept } => {
                if ctx.pane(pane).is_none() {
                    return;
                }
                let all = self.looks.entry(pane).or_default();
                all.push(kept);
                let over = all.len().saturating_sub(looks::MOST);
                all.drain(..over);
                self.changed(ctx);
            }
            PhoneEvent::OldExited { pane, old } => {
                match ctx.replace_program(pane, Some(cli::tab_command())) {
                    Ok(()) => {
                        if let Some(slot) = ctx.pane_mut(pane) {
                            slot.opts.insert(cli::MARK.into(), "1".into());
                        }
                        eprintln!(
                            "switchboard server: the phone app was restarted on the new build in pane {pane}"
                        );
                        self.event(
                            ctx,
                            PhoneEvent::Restarting {
                                old,
                                seen: false,
                                until: std::time::Instant::now() + STARTING,
                            },
                        );
                    }
                    Err(e) => {
                        let said = format!(
                            "Phone app: couldn't start it again on the new build ({e:#}). {}",
                            cli::status_words()
                        );
                        eprintln!("switchboard server: {said}");
                        ctx.say(None, &said);
                    }
                }
            }
            PhoneEvent::Restarting { old, seen, until } => {
                let runs = cli::running_app().is_some_and(|app| app.pid != old);
                let stopped_after_starting = seen && !runs;
                let waited = std::time::Instant::now() >= until;
                if waited && runs {
                    return;
                }
                if !waited && !stopped_after_starting {
                    let seen = seen || runs;
                    ctx.send_later(
                        Duration::from_millis(250),
                        To::<Phone>::event(PhoneEvent::Restarting { old, seen, until }),
                    );
                    return;
                }
                let said = format!(
                    "Phone app: it didn't start again on the new build. {} Its tab and {} say why.",
                    cli::status_words(),
                    super::log::file().display()
                );
                eprintln!("switchboard server: {said}");
                ctx.say(None, &said);
            }
            PhoneEvent::Finished(done) => ctx.phone_finished(done),
            PhoneEvent::TabRead => self.changed(ctx),
            PhoneEvent::Publish => {
                self.due = false;
                let views = self.views(ctx);
                let line = self.snapshot(ctx, views).to_string();
                if line == self.last {
                    return;
                }
                self.watchers.retain(|w| w.send(line.clone()).is_ok());
                self.last = line;
            }
        }
    }

    /// Every Claude tab in the sidebar's groups and order: its group, badge
    /// and words as the sidebar has them (`drawer::fields`), its repository
    /// and branch (for the drawer's search), what it waits on, the tool
    /// call it is on (`doing_json`), its last turn, and the prompt it shows while waiting; and mission control's
    /// views the phone's panel lists (`phone_views`), none while Settings'
    /// `phone_views` is off.
    fn snapshot(&self, ctx: &dyn Ctx, views: Option<Value>) -> Value {
        let r = Rules::now();
        let looks_on = settings::is_on(Key::PHONE_LOOK_PICTURES);
        // A tab on a dialog before its session starts (trust this folder)
        // has no state, since no hook has run, yet waits on you: it is
        // shown waiting, the dialog as its prompt.
        let mut dialogs = HashMap::new();
        let tabs: Vec<_> = ctx
            .sidebar_all_tabs()
            .into_iter()
            .filter_map(|mut t| {
                let pane = t.claude_pane?;
                if let Some(dialog) = ctx.remote_dialog(pane) {
                    t.state = crate::sidebar::TabState::Waiting;
                    dialogs.insert(pane, dialog);
                }
                Some(t)
            })
            .collect();
        let tabs: Vec<Value> = drawer::staged(&tabs, &r)
            .into_iter()
            .filter_map(|(stage, t)| {
                let pane = t.claude_pane?;
                let waiting =
                    t.state == crate::sidebar::TabState::Waiting || ctx.remote_asking(pane);
                let prompt = waiting
                    .then(|| ctx.remote_prompt_of(pane))
                    .flatten()
                    .map(|p| prompt_json(&p))
                    .or_else(|| dialogs.get(&pane).map(dialog_json));
                let file = ctx.sidebar_row(pane).and_then(|r| r.transcript.as_ref());
                let transcript = file.map(|p| p.to_string_lossy().into_owned());
                // What another tab's Claude reaches it by, `SendMessage`'s
                // address, which names a message it sent (`web::sender_name`).
                let address = ctx
                    .sidebar_row(pane)
                    .and_then(|r| r.session.as_ref()?.socket.as_ref())
                    .map(|s| format!("uds:{s}"));
                // The pictures its Claude showed in this conversation,
                // none while Settings turns them off.
                let shown: Vec<&looks::Look> = self
                    .looks
                    .get(&pane)
                    .into_iter()
                    .flatten()
                    .filter(|_| looks_on)
                    .filter(|k| Some(&k.transcript) == file)
                    .map(|k| &k.look)
                    .collect();
                let branch = ctx.tab_branch(t.id);
                let mut tab = json!({
                    "tab": t.id.to_string(),
                    "index": t.index,
                    "name": t.name,
                    "repo": t.repo_dir.as_ref().and_then(|d| d.file_name()).map(|n| n.to_string_lossy().into_owned()),
                    "branch": branch,
                    "pane": pane.to_string(),
                    "wait": t.wait,
                    "transcript": transcript,
                    "address": address,
                    "looks": shown,
                    "turn": t.turn.as_ref().map(|turn| json!({
                        "prompt": turn.prompt,
                        "reply": turn.reply,
                        "at": turn.at,
                    })),
                    "doing": t.doing.as_ref().map(doing_json),
                    "prompt": prompt,
                    "stoppable": ctx.remote_stoppable(pane).is_ok(),
                    // Waiting on something on its screen the phone can't
                    // read, for which the channel offers the screen.
                    "unread": waiting && prompt.is_none() && ctx.remote_unread(pane),
                    "tab_views": Self::tab_rows(ctx, t.id),
                });
                if let Some(tab) = tab.as_object_mut() {
                    tab.extend(drawer::fields(t, stage, &r));
                }
                Some(tab)
            })
            .collect();
        // Whether Remind me is offered, sent again as Settings changes it,
        // and the reminder box's times with the clock time each means now,
        // as the box shows them.
        json!({
            "tabs": tabs,
            "views": views,
            "reminders": r.reminders,
            // Whether the screen view is offered (Settings' phone_screen).
            "screen": settings::is_on(Key::PHONE_SCREEN),
            "remind_times": remind_times(&util::local_now()),
            "tab_view_reads": self.reads.lock().map_or(0, |r| r.answered),
        })
    }

    // ── A tab's own views (boards 189 and 190) ──────────────────────────────

    /// What of its PR, its ticket and its note a tab has, as rows of the
    /// panel's list in that order, from what the server holds. The note
    /// only while `phone_tab_note` is on.
    fn tab_rows(ctx: &dyn Ctx, tab: TabId) -> Value {
        if !tab_views_on() {
            return Value::Null;
        }
        let mut rows = Vec::new();
        if let Some(pr) = ctx
            .tab_current_pr(tab)
            .filter(|_| settings::is_on(Key::GITHUB))
        {
            rows.push(tab_views::pr_row(pr.number, Self::pr_facts(ctx, tab, &pr)));
        }
        if let Some(short) = ctx.ticket_short_any(tab) {
            rows.push(tab_views::ticket_row(&short, ctx.ticket_held(&short)));
        }
        if let Some(note) = Self::tab_note(ctx, tab) {
            rows.push(tab_views::note_row(&note));
        }
        Value::Array(rows)
    }

    /// What the lookups last said of the tab's PR.
    fn pr_facts<'a>(ctx: &'a dyn Ctx, tab: TabId, pr: &TabPr) -> Option<&'a crate::facts::PrFacts> {
        ctx.tab_pr_facts(pr).or_else(|| {
            ctx.facts()
                .get(&tab)
                .and_then(|f| f.pr.as_ref())
                .filter(|f| f.number == pr.number)
        })
    }

    /// The tab's note as M-e finds it, while the phone may show it.
    fn tab_note(ctx: &dyn Ctx, tab: TabId) -> Option<String> {
        settings::is_on(Key::PHONE_TAB_NOTE)
            .then(|| ctx.note_for(tab))
            .flatten()
    }

    /// `phone-tab [-a] <pr|ticket|note> -t <pane>`: the tab's view of that
    /// kind as JSON for the phone, from what the server holds and the copy
    /// its view on the computer last read, the files read off this task; a
    /// PR or ticket read again in the background as it opens, at most once
    /// a minute, and at once with `-a`, "Read it again" (`read_again`).
    /// Refused for a pane not running Claude, a kind the tab hasn't, and
    /// while the phone app, its tab's views or (for the note)
    /// `phone_tab_note` are off.
    pub(crate) fn tab_asked(
        &mut self,
        ctx: &mut dyn Ctx,
        kind: &str,
        pane: PaneId,
        again: bool,
        reply: oneshot::Sender<Answer>,
    ) {
        let answer = |reply: oneshot::Sender<Answer>, r: Reply| {
            let _ = reply.send(Answer::Reply(r));
        };
        match self.tab_read(ctx, kind, pane, again) {
            Err(why) => answer(reply, Reply::fail(why)),
            Ok(read) => {
                tokio::task::spawn_blocking(move || {
                    let r = match read() {
                        Ok(v) => Reply::ok(format!("{v}\n")),
                        Err(why) => Reply::fail(why),
                    };
                    answer(reply, r);
                });
            }
        }
    }

    /// What `tab_asked` reads off the task, worked out on it.
    #[allow(clippy::type_complexity)]
    fn tab_read(
        &self,
        ctx: &dyn Ctx,
        kind: &str,
        pane: PaneId,
        again: bool,
    ) -> Result<Box<dyn FnOnce() -> Result<Value, String> + Send>, String> {
        if !settings::is_on(Key::PHONE) {
            return Err("The phone app is off.".into());
        }
        if !tab_views_on() {
            return Err("A tab's views on the phone are off.".into());
        }
        let kind = tab_views::Kind::of(kind)
            .ok_or_else(|| format!("phone-tab takes pr, ticket or note, not {kind}"))?;
        ctx.remote_claude_pane(pane)?;
        let tab = ctx
            .pane(pane)
            .map(|slot| slot.tab)
            .ok_or_else(|| format!("no pane {pane}"))?;
        let dir = ctx
            .tab_path(tab)
            .map(std::path::Path::to_path_buf)
            .or_else(|| ctx.pane_dir(pane));
        let reader = Reader {
            reads: self.reads.clone(),
            tx: ctx.to::<Phone>(),
            again,
        };
        match kind {
            tab_views::Kind::Pr => {
                let pr = ctx
                    .tab_current_pr(tab)
                    .filter(|_| settings::is_on(Key::GITHUB))
                    .ok_or("This tab has no PR.")?;
                let facts = Self::pr_facts(ctx, tab, &pr).cloned();
                let url = facts.as_ref().map(|f| f.url.clone()).unwrap_or_default();
                let body = ctx.pr_body_held(&url);
                let facts_at = ctx.part::<crate::sources::Sources>().pr_read_at(&url);
                // The PR as the PR view reads it: by its number when it
                // isn't the branch's, as M-v opens it, else the branch's.
                let doc = match ctx.tab_current_pr_elsewhere(tab) {
                    Some(pr) => pr
                        .repo
                        .map(|repo| tab_reads::Doc::Numbered(repo, pr.number)),
                    None => dir.map(tab_reads::Doc::Branch),
                };
                Ok(Box::new(move || {
                    let file = doc.as_ref().and_then(tab_reads::Doc::file);
                    let read = doc.zip(file.clone()).map(|(d, f)| reader.read(d, &f));
                    // Its time before its words: one written between is newer.
                    let copy_at = file.as_deref().and_then(tab_reads::read_at);
                    let copy = file
                        .as_deref()
                        .and_then(util::read_json)
                        .filter(|c| tab_views::is_of(c, pr.number));
                    let newer_copy = facts_at.is_some_and(|facts| copy_at > Some(facts));
                    let mut view = tab_views::pr_json(
                        pr.number,
                        facts.as_ref(),
                        copy.as_ref(),
                        body.as_deref(),
                        newer_copy,
                    );
                    view["again"] = read.unwrap_or(Value::Null);
                    if facts.is_some() && (copy.is_none() || !newer_copy) {
                        tab_reads::from_lookups(&mut view["again"], facts_at);
                    }
                    Ok(view)
                }))
            }
            tab_views::Kind::Ticket => {
                // One of a service turned off only when it was chosen for the
                // tab, as its row lists it (`ticket_short_any`), so its view
                // shows the copy last read and says it isn't read again.
                let chosen = || {
                    let kept = ctx.tab(tab)?.opts.get(crate::views::TAB_TICKET)?;
                    crate::tickets::Ticket::parse(kept)
                };
                let ticket = dir
                    .as_deref()
                    .and_then(|d| ctx.tab_ticket_at(tab, d))
                    .filter(|t| t.source().is_on())
                    .or_else(chosen)
                    .ok_or("This tab has no ticket.")?;
                let held = ctx.ticket_held(&ticket.short()).cloned();
                Ok(Box::new(move || {
                    let file = ticket.cache_file();
                    let read = reader.read(tab_reads::Doc::Ticket(ticket.clone()), &file);
                    // What the Tickets view holds of it or its view's last
                    // copy, whichever was updated last.
                    let last = util::read_json(&file);
                    let copy = tab_views::newer(held, last.clone());
                    let mut view = tab_views::ticket_json(&ticket, copy.as_ref());
                    view["again"] = read;
                    if copy != last {
                        tab_reads::from_lookups(&mut view["again"], None);
                    }
                    Ok(view)
                }))
            }
            tab_views::Kind::Note => {
                if !settings::is_on(Key::PHONE_TAB_NOTE) {
                    return Err("A tab's note on the phone is off.".into());
                }
                let note = Self::tab_note(ctx, tab).ok_or("This tab has no note.")?;
                Ok(Box::new(move || {
                    let path = crate::notes::store::notes_dir().join(&note);
                    let text = std::fs::read_to_string(path)
                        .map_err(|_| "The tab's note couldn't be read.".to_string())?;
                    Ok(tab_views::note_json(&note, &text))
                }))
            }
        }
    }
}

/// What reads a tab's PR or ticket again for the phone, off the server's
/// task: the reads shared with `Phone`, and its events' sender.
struct Reader {
    reads: std::sync::Arc<std::sync::Mutex<tab_reads::Reads>>,
    tx: To<Phone>,
    /// "Read it again": at once, whatever the minute.
    again: bool,
}

impl Reader {
    /// `doc` read again in the background when it is due and its service
    /// is on, its answer kept in `file`, its view's cache file, and the
    /// phone told once it answers (`PhoneEvent::TabRead`); what the view
    /// says of the read now (`Reads::json`).
    fn read(self, doc: tab_reads::Doc, file: &std::path::Path) -> Value {
        let refused = doc.refused();
        let mut reads = self.reads.lock().unwrap_or_else(|e| e.into_inner());
        let runs = tokio::runtime::Handle::try_current().is_ok();
        if refused.is_none() && runs && reads.start(file, self.again, std::time::Instant::now()) {
            let (shared, tx, file) = (self.reads.clone(), self.tx, file.to_path_buf());
            tokio::spawn(async move {
                let read = match doc.fetch().await {
                    Ok(copy) => tab_reads::keep(&file, &copy),
                    Err(why) => Err(why),
                };
                // The lookups look again too, as they do when M-v opens, so
                // the PR's row and the sidebar agree with what was read.
                if read.is_ok() && !matches!(doc, tab_reads::Doc::Ticket(_)) {
                    util::append_quietly(crate::paths::state_dir().join("github"), "\n");
                }
                shared
                    .lock()
                    .unwrap_or_else(|e| e.into_inner())
                    .answer(&file, read);
                tx.send(PhoneEvent::TabRead);
            });
        }
        reads.json(file, refused)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_working_panes_tool_call_reads_as_its_tool_first_line_and_start() {
        let doing = crate::agent::Doing {
            tool: "Bash".into(),
            arg: "cargo test phone\n  --all".into(),
            since: 1_700_000_000,
            call: "toolu_1".into(),
        };
        assert_eq!(
            doing_json(&doing),
            json!({"tool": "Bash", "arg": "cargo test phone", "since": 1_700_000_000})
        );
    }
}

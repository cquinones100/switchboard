//! The server's side of the phone app: the box a phone is paired in
//! (`pair_ask`, which the core protocol's `pair-phone` opens), and, after
//! the server takes over from another build, the phone app started again in
//! its tab on this one (`Phone::after_upgrade`), since a program a pane
//! runs keeps the build it started with. What the phone is shown and does
//! goes through the core protocol as any frontend's does
//! (src/mux/frontends).

use std::time::Duration;

use crate::mux::PaneId;
use crate::mux::part::{Ctx, Part, To};
use crate::settings::Key;
use crate::{settings, util};

use super::cli;

/// The phone app's part, which holds nothing of its own.
#[derive(Default)]
pub struct Phone;

#[derive(Debug)]
pub enum PhoneEvent {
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
}

/// How long the app an older build ran has to stop after it is asked
/// before it is killed, and how long the one started in its place has to
/// be running (not stopped after writing its lock) before it counts as
/// started; the screen says so when it isn't.
const STOPPING: Duration = Duration::from_secs(10);
const STARTING: Duration = Duration::from_secs(15);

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

/// A box asking you to type the code `device` shows
/// (board 168), over the screen of the client used last. A typed code
/// rather than a yes, so a stray Enter pairs nothing: Enter with the
/// right code pairs it, Esc refuses it. `after` is given what came of it.
pub(crate) fn pair_ask(
    ctx: &mut dyn Ctx,
    device: &str,
    after: impl FnOnce(&mut dyn Ctx, Result<String, String>) + Send + 'static,
) -> Result<(), String> {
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
            let typed = match outcome {
                crate::ui::Outcome::Picked(p) => Some(p.value),
                _ => None,
            };
            let came = pair_answered(typed.as_deref());
            let (Ok(said) | Err(said)) = &came;
            ctx.say(Some(client), said);
            after(ctx, came);
        })),
    );
    Ok(())
}

/// The code typed for the phone waiting to pair, or none for a refusal:
/// what came of it, in words.
pub(crate) fn pair_answered(code: Option<&str>) -> Result<String, String> {
    let Some(code) = code else {
        crate::phone::pairing::cancel();
        return Err("Refused the phone.".into());
    };
    let approval = crate::phone::pairing::approve(code, util::now_ms());
    match approval {
        crate::phone::pairing::Approval::Paired(_) => Ok(approval.words()),
        _ => Err(approval.words()),
    }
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
        }
    }
}

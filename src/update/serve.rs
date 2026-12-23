//! The server's side of updates, as repo-update.sh's `check`, `periodic`,
//! `now` and `prompt` were: a look as a terminal attaches and every hour on
//! the server's tick, run off the server's task, and the box offering what
//! it found on the client used last. The box is a menu, "Update now" first
//! so Enter alone updates, then "Not now"; Esc, q or a click outside it is
//! "Not now" too. Either answer is recorded (`update-offered`), so the
//! hourly look doesn't ask about that release again; a box closed by the
//! server for a newer one isn't an answer, so coming back after hours shows
//! what is new now, as repo-update.sh closed a prompt left open for a newer
//! look.
//!
//! "Update now" opens a tab running `switchboard update --tag <tag>
//! --hold`, which downloads, checks and swaps the binary and then runs the
//! guided setup with that tab's terminal, as the popup ran setup.sh; the
//! server itself goes on with the code it started with until it restarts
//! on the new one, which the tab offers to do in place (src/mux/upgrade.rs). M-p's "Update Switchboard" looks at once
//! whatever the setting says and says when there is nothing new or GitHub
//! can't be reached; its "Run Switchboard's setup" opens the guided setup
//! in a tab the same way. Each look also pulls the git repository your
//! CLAUDE.md's rules come from, when claude.json names one (`pull_rules`).

use std::process::{Command as Process, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use ratatui::buffer::Buffer;

use super::{Decision, Release, Version, Why};
use crate::mux::PaneId;
use crate::mux::input::{Key, Mouse};
use crate::mux::part::{Ctx, CtxExt, Part};
use crate::mux::server::{ClientId, Event};
use crate::ui::{Look, Menu, MenuOption, Outcome, Overlay, Step};
use crate::{paths, settings, util};

/// What the server keeps for updates.
#[derive(Default)]
pub struct Updates {
    /// A look is under way, so another isn't started beside it.
    checking: bool,
    /// When your rules' repository was last pulled, and whether a pull is
    /// under way (`pull_rules`).
    rules_pulled: Option<Instant>,
    rules_pulling: Arc<AtomicBool>,
    /// The box up now, if one is.
    prompt: Option<Prompt>,
    /// What the last look found, and when: a terminal attaching just after
    /// a look (the server's first tick looks before anyone has attached)
    /// is offered from it rather than GitHub being asked again.
    last: Option<(Instant, Vec<Release>)>,
    serial: u64,
}

/// A box up on a client, offering a release.
struct Prompt {
    client: ClientId,
    tag: String,
    serial: u64,
}

/// What a look off the server's task found.
#[derive(Debug)]
pub enum UpdateEvent {
    Checked {
        why: Why,
        /// The client it is for, when one asked or attached.
        client: Option<ClientId>,
        /// The releases, or what went wrong, in words.
        found: Result<Vec<Release>, String>,
    },
}

/// The names of its commands, as keys.json binds them.
pub mod commands {
    pub const UPDATE_SWITCHBOARD: &str = "update-switchboard";
    pub const RUN_SETUP: &str = "run-setup";
}

/// Its commands, for the palette and keys.json, each with its key by
/// default.
pub fn manifest() -> switchboard_plugin_api::Manifest {
    use commands::*;
    switchboard_plugin_api::Manifest::new("updates", "")
        .palette(
            UPDATE_SWITCHBOARD,
            "Update Switchboard: look for a newer release now, and install it with its setup",
            "It asks GitHub whatever Settings' \"Update check\" says, offering the newer releases in a box, or saying why there is nothing to take. A build from source is told how to take one instead.",
            &["switchboard", "update", "release"],
            None,
        )
        .palette(
            RUN_SETUP,
            "Run Switchboard's setup, to put in place what isn't or answer a question said no to",
            "The guided switchboard setup runs in a tab of its own, asking about each part: Claude Code's hooks, statusline and permissions, Switchboard's instructions and the skills. The tab stays until you press Enter.",
            &["switchboard", "setup", "claude"],
            None,
        )
}

/// The box: a menu, under a kind of its own so a newer look can find it and
/// close it without touching any other menu.
struct UpdateBox(Menu);

impl Overlay for UpdateBox {
    fn kind(&self) -> &'static str {
        "update"
    }

    fn draw(&mut self, buf: &mut Buffer, look: &Look) {
        self.0.draw(buf, look);
    }

    fn stands_out(&self) -> Option<ratatui::layout::Rect> {
        self.0.stands_out()
    }

    fn drawn(&self) -> Option<&crate::ui::draw::Drawn> {
        self.0.drawn()
    }

    fn key(&mut self, key: Key, look: &Look) -> Step {
        self.0.key(key, look)
    }

    fn mouse(&mut self, mouse: Mouse, look: &Look) -> Step {
        self.0.mouse(mouse, look)
    }

    fn paste(&mut self, text: &str, look: &Look) -> Step {
        self.0.paste(text, look)
    }

    fn deadline(&self) -> Option<Instant> {
        Overlay::deadline(&self.0)
    }
}

const UPDATE_NOW: usize = 0;
const NOT_NOW: usize = 1;
/// How long what a look found stands for a terminal attaching after it.
const FRESH: std::time::Duration = std::time::Duration::from_secs(60);

impl Part for Updates {
    fn manifest() -> switchboard_plugin_api::Manifest {
        manifest()
    }

    /// M-p's commands.
    fn run(&mut self, ctx: &mut dyn Ctx, client: ClientId, name: &str, _: Option<PaneId>) {
        match name {
            commands::UPDATE_SWITCHBOARD => {
                self.pull_rules(Why::Asked);
                self.look(ctx, Why::Asked, Some(client));
            }
            commands::RUN_SETUP => tab(ctx, client, &["update", "--setup", "--hold"]),
            _ => {}
        }
    }

    fn name(&self) -> &'static str {
        "updates"
    }

    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        self.tick(ctx);
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<UpdateEvent>() {
            self.event(ctx, *event);
        }
    }
}

impl Updates {
    /// On the server's tick: the hourly look, once the hour since the last
    /// one is up.
    fn tick(&mut self, ctx: &mut dyn Ctx) {
        self.pull_rules(Why::Hourly);
        if self.checking || !super::looks_by_itself() {
            return;
        }
        if !super::allowed(Why::Hourly, &update_setting(false)) {
            return;
        }
        if super::hour_up(super::last_checked(), util::now_secs()) {
            self.look(ctx, Why::Hourly, None);
        }
    }

    /// A terminal attached: a look, offering anything newer on it, or
    /// what a look that finished within `FRESH` found.
    pub fn attached(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        self.pull_rules(Why::Attach);
        if !super::looks_by_itself() || !super::allowed(Why::Attach, &update_setting(true)) {
            return;
        }
        let fresh = self
            .last
            .as_ref()
            .filter(|(at, _)| !self.checking && at.elapsed() < FRESH)
            .map(|(_, releases)| releases.clone());
        match fresh {
            Some(releases) => self.event(
                ctx,
                UpdateEvent::Checked {
                    why: Why::Attach,
                    client: Some(client),
                    found: Ok(releases),
                },
            ),
            None => self.look(ctx, Why::Attach, Some(client)),
        }
    }

    /// Looks for releases off the server's task. The time is recorded as it
    /// starts, as repo-update.sh did, so a look that fails waits its hour
    /// too rather than being tried on every tick.
    fn look(&mut self, ctx: &mut dyn Ctx, why: Why, client: Option<ClientId>) {
        if self.checking {
            if why == Why::Asked {
                ctx.say(client, "Switchboard is already looking for updates.");
            }
            return;
        }
        self.checking = true;
        super::mark_checked(util::now_secs());
        if why == Why::Asked {
            ctx.say(client, "Looking for Switchboard updates…");
        }
        let tx = ctx.answers(client);
        tokio::spawn(async move {
            let found = super::release::list("Switchboard update check")
                .await
                .map_err(|e| e.to_string());
            tx.send(Event::to::<Updates>(UpdateEvent::Checked {
                why,
                client,
                found,
            }));
        });
    }

    fn event(&mut self, ctx: &mut dyn Ctx, event: UpdateEvent) {
        let UpdateEvent::Checked { why, client, found } = event;
        self.checking = false;
        let client = client
            .filter(|c| ctx.clients().contains_key(c))
            .or_else(|| ctx.latest_client());
        let releases = match found {
            Ok(releases) => {
                self.last = Some((Instant::now(), releases.clone()));
                releases
            }
            Err(why_not) => {
                if why == Why::Asked {
                    ctx.say(
                        client,
                        &format!("Couldn't look for Switchboard updates: {why_not}"),
                    );
                }
                return;
            }
        };
        let current = Version::current();
        let offered = super::last_offered();
        match super::decide(
            why,
            &releases,
            &current,
            super::release::this_target(),
            offered.as_deref(),
        ) {
            Decision::Quiet => {}
            Decision::UpToDate => ctx.say(
                client,
                &format!(
                    "Switchboard {current} is up to date ({}).",
                    env!("SWITCHBOARD_COMMIT")
                ),
            ),
            // A build from source isn't offered a release in its place
            // unless its looks were turned on (SWITCHBOARD_UPDATES=on): it
            // is told how to take it instead, as `switchboard update` says.
            Decision::Offer(newer) if !super::is_release_build() && !super::looks_by_itself() => {
                ctx.say(client, &super::from_source_text(&newer[0].version));
            }
            Decision::Offer(newer) => {
                if let Some(client) = client {
                    self.offer(ctx, client, &newer, &current);
                }
            }
        }
    }

    /// The box, on `client`. One still up for the same release on the same
    /// client is left as it is; any other is closed first, unanswered.
    fn offer(&mut self, ctx: &mut dyn Ctx, client: ClientId, newer: &[Release], current: &Version) {
        let newest = &newer[0];
        if let Some(open) = &self.prompt {
            if open.tag == newest.tag && open.client == client {
                return;
            }
            let old = open.client;
            self.prompt = None;
            ctx.close_overlays(old, "update");
        }
        self.serial += 1;
        let serial = self.serial;
        self.prompt = Some(Prompt {
            client,
            tag: newest.tag.clone(),
            serial,
        });
        let menu = Menu::new(
            "Switchboard",
            vec![
                MenuOption::new(format!("Update now, to {}", newest.version)),
                MenuOption::new("Not now"),
            ],
        )
        .body(super::offer_text(newer, current, util::now_secs()));
        let tag = newest.tag.clone();
        let then = Box::new(move |ctx: &mut dyn Ctx, c: ClientId, outcome: Outcome| {
            // Closed by a newer look (`offer`, running now): no answer, so it
            // asks again.
            let Some(updates) = ctx.parts_mut().try_get_mut::<Updates>() else {
                return;
            };
            if updates.prompt.as_ref().map(|p| p.serial) != Some(serial) {
                return;
            }
            updates.prompt = None;
            super::mark_offered(&tag);
            if outcome == Outcome::Chose(UPDATE_NOW) {
                // Offered to a build from source only when its looks were
                // turned on, which is the asking `--force` stands for.
                if super::is_release_build() {
                    tab(ctx, c, &["update", "--tag", &tag, "--hold"]);
                } else {
                    tab(ctx, c, &["update", "--tag", &tag, "--force", "--hold"]);
                }
            } else {
                debug_assert!(matches!(
                    outcome,
                    Outcome::Chose(NOT_NOW) | Outcome::Dismissed
                ));
            }
            // How updates also arrive, once, whichever the answer
            // (tip.sh's `updates`, after any prompt answered).
            ctx.tip("updates", Some(c));
        });
        ctx.open(client, Box::new(UpdateBox(menu)), Some(then));
    }
}

impl Updates {
    /// Your CLAUDE.md's rules, when claude.json names the git repository
    /// they live in: pulled with each look the update_check setting allows,
    /// hourly, as a terminal attaches, or asked for, fast-forward only, by
    /// setup's `claude-md` part, which also writes `~/.claude/CLAUDE.md`
    /// again if it must (repo-update.sh's pull beside its look). It runs
    /// whether or not this binary looks for releases, since your rules
    /// change apart from Switchboard, and one at a time, off the server's
    /// task, so nothing it waits on holds anything up.
    ///
    /// It never asks for anything: git's own prompt is off, and so is its
    /// askpass (`GIT_ASKPASS=false`, which fails at once; a credential
    /// helper still answers first), ssh may not open an askpass dialog
    /// (`SSH_ASKPASS_REQUIRE=never`), and its input is closed;
    /// `SWITCHBOARD_PULL_ONLY` keeps it from cloning, which is the setup's.
    fn pull_rules(&mut self, why: Why) {
        if !super::allowed(why, &update_setting(why == Why::Attach)) {
            return;
        }
        let hour = Duration::from_secs(super::CHECK_EVERY as u64);
        if why == Why::Hourly && self.rules_pulled.is_some_and(|at| at.elapsed() < hour) {
            return;
        }
        if tokio::runtime::Handle::try_current().is_err()
            || self.rules_pulling.swap(true, Ordering::SeqCst)
        {
            return;
        }
        self.rules_pulled = Some(Instant::now());
        let pulling = self.rules_pulling.clone();
        tokio::task::spawn_blocking(move || {
            pull_rules_now();
            pulling.store(false, Ordering::SeqCst);
        });
    }
}

/// How long what stopped the app's update stays up, which nobody waits for.
const APP_FAILURE_SECONDS: u64 = 60;

/// After a restart on a new build, the installed macOS app brought to it too
/// (`super::app`), off the server's task and in a process of its own, since
/// it may build the app for minutes. Only what stops it is said. Not after a
/// server with a state of its own, whose home, and app, are your workspace's.
pub fn bring_app(ctx: &mut dyn Ctx) {
    let is_wanted = super::install::installed_app().is_some()
        && !crate::demo::running()
        && !crate::setup::state_of_its_own();
    let Some(binary) = crate::mux::upgrade::binary().filter(|_| is_wanted) else {
        return;
    };
    let tx = ctx.answers(None);
    // A thread of its own, since the runtime waits for a blocking task as the
    // server ends, which would hold its lock until the build was done.
    std::thread::spawn(move || {
        let ran = Process::new(binary)
            .args(["update", "--app-after-restart"])
            .stdin(Stdio::null())
            // It goes on when the server ends, with no one to read it.
            .stdout(Stdio::null())
            .output();
        let why = match ran {
            Ok(ran) if ran.status.success() => return,
            Ok(ran) => String::from_utf8_lossy(&ran.stderr).trim().to_string(),
            Err(e) => e.to_string(),
        };
        let why = why.trim_start_matches("switchboard update: ").to_string();
        let text = format!("The macOS app wasn't updated: {why}");
        // For when no one is attached to be told.
        eprintln!("switchboard server: {text}");
        tx.send(Event::Run(Box::new(move |ctx: &mut dyn Ctx| {
            // Of a kind of its own, which leaves up the restart's message
            // and its list of commits.
            ctx.say_as(None, &text, APP_FAILURE_SECONDS, "app-update");
        })));
    });
}

/// A tab in the client's session running this binary with `args`.
fn tab(ctx: &mut dyn Ctx, client: ClientId, args: &[&str]) {
    let Some(session) = ctx.clients().get(&client).map(|c| c.session.clone()) else {
        return;
    };
    let exe = match util::exe() {
        Ok(exe) => exe,
        Err(e) => {
            ctx.say(Some(client), &format!("Couldn't find switchboard: {e:#}"));
            return;
        }
    };
    let mut command = vec![exe.to_string_lossy().into_owned()];
    command.extend(args.iter().map(|a| a.to_string()));
    let name = if args.contains(&"--setup") {
        "Switchboard setup"
    } else {
        "Switchboard update"
    };
    if let Err(e) = ctx.new_tab(
        &session,
        Some(paths::home()),
        Some(command),
        Some(name.to_string()),
        crate::mux::server::Opened::Front,
    ) {
        ctx.say(Some(client), &format!("Couldn't open a tab for it: {e:#}"));
    }
}

/// `switchboard setup claude-md` as the update check runs it, when
/// claude.json names a repository.
fn pull_rules_now() {
    let names_repo = util::read_json(paths::config_dir().join("claude.json"))
        .and_then(|v| v.get("repo").and_then(|r| r.as_str()).map(str::to_string))
        .is_some_and(|r| !r.trim().is_empty());
    let Ok(exe) = util::exe() else {
        return;
    };
    if !names_repo {
        return;
    }
    let _ = Process::new(exe)
        .args(["setup", "claude-md"])
        .env("SWITCHBOARD_PULL_ONLY", "true")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ASKPASS", "false")
        .env("SSH_ASKPASS_REQUIRE", "never")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status();
}

/// The update_check setting's value: "hourly", "open" or "off"; read from
/// the file when `fresh` (a terminal attaching, which is rare), else as the
/// server last read it (every tick).
fn update_setting(fresh: bool) -> String {
    if fresh {
        settings::setting(settings::Key::UPDATE_CHECK)
    } else {
        settings::cached(settings::Key::UPDATE_CHECK)
    }
    .and_then(|v| v.as_str().map(str::to_string))
    .unwrap_or_else(|| "hourly".to_string())
}

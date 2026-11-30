//! Keeping the computer awake on the server (src/awake): the check on every
//! tick, from the sidebar's model of each tab and autopilot's count of its
//! open tabs, both already worked out from what the server holds; the hold
//! taken and let go off the server's task, since taking it starts
//! `caffeinate`; M-p's "Keep the computer awake until I say"; `list`'s
//! `awake`; and the hold let go before an upgrade's exec.

use crate::settings::Key;
use std::time::Instant;

use serde_json::{Value, json};

use super::Awake;
use super::{Step, Why};
use crate::mux::part::{Ctx, Part};
use crate::mux::server::ClientId;
use crate::mux::upgrade::Handover;
use crate::platform::KeepAwake;
use crate::settings;
use crate::sidebar::model::TabState;

/// What the work off the task answers.
pub enum AwakeEvent {
    /// The hold taken, or `None` where it couldn't be.
    Taken(Option<KeepAwake>),
}

/// A hold let go off the task: letting `caffeinate` go waits for it to end.
fn let_go(hold: KeepAwake) {
    match tokio::runtime::Handle::try_current() {
        Ok(runtime) => {
            runtime.spawn_blocking(move || drop(hold));
        }
        Err(_) => drop(hold),
    }
}

impl Part for Awake {
    fn name(&self) -> &'static str {
        "awake"
    }

    fn on_tick(&mut self, ctx: &mut dyn Ctx) {
        self.check(ctx);
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        let Ok(event) = event.downcast::<AwakeEvent>() else {
            return;
        };
        match *event {
            AwakeEvent::Taken(hold) => match self.taken(hold) {
                Ok(true) => ctx.redraw_everywhere(),
                Ok(false) => eprintln!(
                    "switchboard server: couldn't keep the computer awake ({} said no)",
                    crate::platform::NAME
                ),
                Err(not_wanted) => let_go(not_wanted),
            },
        }
    }

    fn hand_over(&self, handover: &mut Handover) {
        handover.awake_by_hand = self.by_hand;
    }

    fn take_up(&mut self, _ctx: &mut dyn Ctx, handover: &Handover) {
        self.by_hand = handover.awake_by_hand;
    }

    /// Before an upgrade's exec: the hold let go now, since `caffeinate -w`
    /// waits on this process, which the new build carries on as, and that
    /// build takes its own on its first tick (this one's next, when the
    /// exec fails).
    fn before_exec(&mut self) {
        self.held = false;
        self.idle_since = None;
        drop(self.hold.take());
    }
}

impl Awake {
    /// On every tick, and when it is held or let go by hand: what holds the
    /// computer awake counted, and the hold taken or let go.
    fn check(&mut self, ctx: &mut dyn Ctx) {
        let by_hand = self.by_hand;
        let counted = settings::is_on(Key::KEEP_AWAKE) && !by_hand;
        let working = if counted { working(ctx) } else { 0 };
        let autopilot = if counted {
            ctx.autopilot_open_tabs()
        } else {
            0
        };
        let why = super::why(by_hand, working, autopilot);
        match self.step(why, Instant::now()) {
            Step::Take => take(ctx, why),
            Step::LetGo => {
                if let Some(hold) = self.hold.take() {
                    let_go(hold);
                    ctx.redraw_everywhere();
                }
            }
            Step::Stay => {}
        }
        // Said once, the first time work holds it (cheap once shown).
        if self.holding() && matches!(why, Some(Why::Working(_) | Why::Autopilot(_))) {
            ctx.tip("awake", None);
        }
    }

    /// M-p's "Keep the computer awake until I say": held whatever runs,
    /// or, pressed again, back to Settings' rule.
    pub fn by_hand(&mut self, ctx: &mut dyn Ctx, client: ClientId) {
        self.by_hand = !self.by_hand;
        self.check(ctx);
        let text = if self.by_hand {
            "Keeping the computer awake until you say; the same command in M-p lets it sleep again. The display still sleeps."
        } else if settings::is_on(Key::KEEP_AWAKE) {
            "The computer stays awake only while tabs work again, and sleeps two minutes after they're idle."
        } else {
            "The computer sleeps on its own schedule again."
        };
        ctx.say(Some(client), text);
    }

    /// `list`'s `awake`: whether the computer is held awake now, what holds
    /// it (none in the grace after everything went idle), and whether by
    /// hand.
    pub fn json(&self) -> Value {
        json!({
            "holding": self.holding(),
            "why": self.why.map(Why::words),
            "by_hand": self.by_hand,
        })
    }
}

/// The tabs whose Claude works: in the foreground, or with background
/// work or watches running, between turns (a turn that ended over its
/// watches too, which stays Done until seen) or while it waits on you,
/// whose work the sidebar's model leaves out, as the tab shows the
/// question; not a /loop between its ticks, which may wait for hours.
/// A routine's run, a headless Claude in no tab, counts as one.
fn working(ctx: &dyn Ctx) -> usize {
    let runs_work = |pane: Option<crate::mux::PaneId>| {
        pane.and_then(|p| ctx.sidebar_row(p))
            .is_some_and(|r| r.session.is_some() && r.work.count > 0)
    };
    ctx.sidebar_all_tabs()
        .iter()
        .filter(|t| t.state == TabState::Working || t.background > 0 || runs_work(t.claude_pane))
        .count()
        + ctx.routines_running()
}

/// The hold taken off the task, answered with `AwakeEvent::Taken`.
fn take(ctx: &dyn Ctx, why: Option<Why>) {
    if tokio::runtime::Handle::try_current().is_err() {
        return;
    }
    let words = format!(
        "Switchboard keeps it awake: {}",
        why.map_or_else(String::new, Why::words)
    );
    let tx = ctx.to::<Awake>();
    tokio::task::spawn_blocking(move || {
        tx.send(AwakeEvent::Taken(crate::platform::keep_awake(&words)));
    });
}

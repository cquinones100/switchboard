//! What the relay says by itself when a tab needs you or has finished
//! (lib/slack-relay/alerts.js): an alert in the tab's thread carrying what
//! `?` would show, so the answer or the question is readable without asking
//! for it, and for a wait, a line in the thread mentioning you, which is
//! what notifies you and which waits while you're at the computer (see presence.rs). A
//! dialog before a session starts, which no hook reports, is read off the
//! screen.

use std::collections::HashMap;
use std::path::PathBuf;

use futures_util::future::LocalBoxFuture;

use super::buttons::{dialog_buttons, option_buttons, turn_buttons};
use super::followups::{Event, context_footer, warn_context};
use super::homes::{close_home, home_of, in_own_thread};
use super::post::{Button, PostOpts, offer_choice, post, settle_choice, tab_notice};
use super::sending::{self, Kind, Send, Sent};
use super::state::Target;
use super::tabs::{self, Tab, label};
use super::{Cx, Relay};
use crate::util;

/// A tab with no state is checked for a dialog at most this often: reading
/// its screen is a call to the server, and the relay looks at its tabs
/// every second.
pub const DIALOG_CHECK_MS: i64 = 5_000;

/// What this module keeps: when each tab was last checked for a dialog.
#[derive(Default)]
pub struct Memory {
    pub dialog_checked: HashMap<String, i64>,
}

pub const PROMPT_GONE: &str = "This prompt is no longer showing.";

/// Whether the tab an alert was made for is still open under its id,
/// running the process it had then (`State::route_pid`): a Claude tab by
/// its Claude panes, else any pane of the server's windows, asked for once
/// and only when the Claude tabs don't answer. With the server not
/// answering, the route is left alone: typing into it fails by itself.
pub fn route_open(
    cx: &Relay,
    ts: &str,
    alert: &Target,
    tabs: &[Tab],
    windows: &mut Option<Option<Vec<super::mux::Window>>>,
) -> bool {
    if alert.closed {
        return false;
    }
    let Some(pid) = cx.state.borrow().route_pid(ts, alert) else {
        return false;
    };
    if tabs
        .iter()
        .any(|t| t.id == alert.window && t.pids.contains(&pid))
    {
        return true;
    }
    match windows.get_or_insert_with(|| cx.mux.windows()) {
        None => true,
        Some(ws) => ws
            .iter()
            .any(|w| w.id == alert.window && w.panes.iter().any(|p| p.pid == pid)),
    }
}

/// Marks the alerts whose tab has closed, so a reply under one can't reach
/// a tab opened later under the same id, and is refused.
fn mark_closed(cx: &Relay, tabs: &[Tab]) {
    let alerts: Vec<(String, Target)> = cx
        .state
        .borrow()
        .alerts
        .iter()
        .map(|(ts, a)| (ts.clone(), a.clone()))
        .collect();
    let mut windows = None;
    let closed: Vec<String> = alerts
        .into_iter()
        .filter(|(ts, a)| !a.closed && !route_open(cx, ts, a, tabs, &mut windows))
        .map(|(ts, _)| ts)
        .collect();
    if closed.is_empty() {
        return;
    }
    let mut state = cx.state.borrow_mut();
    for ts in &closed {
        if let Some(a) = state.alerts.get_mut(ts) {
            a.closed = true;
        }
    }
    drop(state);
    cx.save();
}

/// A line in a tab's thread mentioning you (in the main DM for a tab with
/// no thread), which is what notifies you; it waits while you're at the computer. A notice for a
/// prompt carries the prompt's buttons, so it can be answered from the
/// notice itself, as long as the prompt is still showing when the notice
/// goes out (`still`), since it may have waited for you to step away.
/// `sent` is what the line is about: as it goes out, its kind's setting
/// is read again (it may have changed, or quiet hours begun, while it was
/// held), and it is counted as notifying only once it is posted. `notice`
/// is the notification's plain line (`tab_notice`).
#[allow(clippy::too_many_arguments)]
pub async fn notify(
    cx: &Cx,
    text: String,
    notice: String,
    home: Option<String>,
    target: Target,
    buttons: Vec<Button>,
    kind: &'static str,
    still: Box<dyn Fn(&Relay) -> bool>,
    sent: Sent,
) -> anyhow::Result<()> {
    let cx2 = cx.clone();
    let send: LocalBoxFuture<'static, anyhow::Result<()>> = Box::pin(async move {
        if sending::send_now(&cx2, sent.kind, sent.autopilot) != Send::Notify {
            cx2.log(&format!(
                "a held line not sent: relay_send_{} no longer notifies",
                sent.kind.name()
            ));
            return Ok(());
        }
        let live = !buttons.is_empty() && still(&cx2);
        let ts = post(
            &cx2,
            &text,
            home.as_deref(),
            PostOpts {
                mention: true,
                buttons: if live { buttons } else { Vec::new() },
                notice: Some(notice),
            },
        )
        .await?;
        let window = target.window.clone();
        cx2.state.borrow_mut().alerts.insert(ts.clone(), target);
        if live {
            offer_choice(&cx2, &window, kind, &ts, &text);
        }
        cx2.save();
        sending::record(
            &cx2,
            &Sent {
                notified: true,
                ..sent
            },
        );
        Ok(())
    });
    super::presence::deliver(cx, send).await
}

/// A prompt that is no longer showing (answered at the computer, or the
/// tab has moved on or closed) leaves no buttons behind.
pub async fn settle_gone(cx: &Relay, tabs: &[Tab]) {
    let offered: Vec<(String, String)> = cx
        .state
        .borrow()
        .choices
        .iter()
        .map(|(id, o)| (id.clone(), o.kind.clone()))
        .collect();
    for (id, kind) in offered {
        let gone = match tabs.iter().find(|t| t.id == id) {
            None => true,
            Some(t) if kind == "wait" => t.state != "waiting",
            Some(t) => t.state != "idle",
        };
        if gone {
            settle_choice(cx, &id, PROMPT_GONE, None).await;
        }
    }
}

/// A tab to alert about, with what its alert shows when it came from a
/// hook's event rather than the tab's state.
struct Due {
    tab: Tab,
    turn: Option<String>,
    transcript: Option<PathBuf>,
    said: Option<String>,
}

pub async fn alert_tabs(cx: &Cx, tabs: &[Tab], events: &[Event]) {
    settle_gone(cx, tabs).await;
    // Homes of tabs that have closed are forgotten. Only a home whose tab
    // isn't a Claude tab needs the server asked whether it is still open.
    let unsure = cx
        .state
        .borrow()
        .homes
        .keys()
        .any(|id| !tabs.iter().any(|t| &t.id == id));
    if unsure && let Some(windows) = cx.mux.windows() {
        let gone: Vec<String> = cx
            .state
            .borrow()
            .homes
            .keys()
            .filter(|id| !windows.iter().any(|w| &&w.id == id))
            .cloned()
            .collect();
        for id in gone {
            close_home(cx, &id).await;
        }
    }
    mark_closed(cx, tabs);
    dialogs(cx, tabs).await;
    // A turn already posted from its hook event (below) whose tab is then
    // marked done, by focusing away from it, counts as reported.
    let posted_turn = |t: &Tab| {
        let state = cx.state.borrow();
        t.state == "done"
            && match (t.since.parse::<f64>(), state.turn_posted.get(&t.id)) {
                (Ok(since), Some(at)) => (since - *at as f64).abs() <= 10.0,
                _ => false,
            }
    };
    // A loop tab finishes a turn on every tick, which is nothing to tell you
    // about; only its waits are.
    let mut due: Vec<Due> = tabs
        .iter()
        .filter(|t| {
            let state = cx.state.borrow();
            (t.state == "waiting" || (t.state == "done" && !t.loop_tab))
                && state.reported.get(&t.id) != Some(&t.since)
                && !state.following.contains_key(&t.id)
        })
        .filter(|t| !posted_turn(t))
        .map(|t| Due {
            tab: t.clone(),
            turn: None,
            transcript: None,
            said: None,
        })
        .collect();
    // A turn that ends in the tab you're looking at is never marked done:
    // you saw it end. Its thread still gets it, from the hook's event and the
    // final message the event carries, so the thread is complete.
    let mut unseen: Vec<Due> = Vec::new();
    for e in events
        .iter()
        .filter(|e| e.event == "done" && !e.handled && e.transcript.is_some())
    {
        let file = PathBuf::from(e.transcript.as_deref().unwrap_or(""));
        let Some(tab) = tabs.iter().find(|t| t.transcript.as_ref() == Some(&file)) else {
            continue;
        };
        // Only the tab in front of you: any other is marked done, and
        // alerted from that above.
        if tab.loop_tab
            || !tab.focused
            || tab.state == "done"
            || tab.state == "waiting"
            || cx.state.borrow().following.contains_key(&tab.id)
        {
            continue;
        }
        let since = format!("turn:{}", e.time);
        if cx.state.borrow().reported.get(&tab.id) == Some(&since) {
            continue;
        }
        unseen.retain(|d| d.tab.id != tab.id);
        unseen.push(Due {
            tab: Tab {
                state: "done".into(),
                since,
                ..tab.clone()
            },
            turn: tabs::turn_from(&file, None, e.last.as_deref()),
            transcript: Some(file),
            said: e.last.clone(),
        });
    }
    due.extend(unseen);
    for d in due {
        alert(cx, d).await;
        cx.save();
    }
}

/// Whether a finished turn another tab's message or a background task
/// started, or one that wrote no reply, is posted in its tab's thread.
pub const OTHER_TURNS: crate::settings::Key = crate::settings::Key::RELAY_SEND_OTHER_TURNS;

/// What becomes of a finished turn: posted, counted as reported without a
/// post, or left for a later tick while its transcript catches up.
enum Turn {
    Post,
    Skip,
    Later,
}

/// A tab waiting on you is always posted; a finished turn only when you
/// started it and it wrote a reply, unless Settings' `OTHER_TURNS` is on.
/// A turn of yours with no reply yet, known from the tab's state, waits, as
/// a follow-up does, for `REPLY_WAIT_MS` after it ended, since Claude Code
/// writes the last words a moment after the Stop hook fires; the next tick
/// looks again. One known from a hook's event (the tab in front of you) has
/// the hook's final message instead, and its event is read only once, so it
/// is decided at once.
fn which_turn(cx: &Cx, due: &Due) -> Turn {
    let tab = &due.tab;
    let posts_every_turn = (cx.settings)(OTHER_TURNS) == Some(serde_json::Value::Bool(true));
    if tab.state == "waiting" || posts_every_turn {
        return Turn::Post;
    }
    let transcript = due.transcript.clone().or_else(|| tab.transcript.clone());
    let Some(found) = transcript.as_deref().and_then(tabs::turn_for) else {
        return Turn::Post;
    };
    let said = due.said.as_deref().is_some_and(|s| !s.trim().is_empty());
    let ended_at = tabs::since_ms(tab.since.trim_start_matches("turn:"));
    let from_state = due.transcript.is_none();
    let may_still_be_written =
        from_state && ended_at.is_some_and(|at| util::now_ms() - at < super::config::REPLY_WAIT_MS);
    match (found.yours, found.replied || said) {
        (true, true) => Turn::Post,
        (true, false) if may_still_be_written => Turn::Later,
        _ => Turn::Skip,
    }
}

async fn alert(cx: &Cx, due: Due) {
    let tab = &due.tab;
    let decided = which_turn(cx, &due);
    if matches!(decided, Turn::Later) {
        return;
    }
    cx.state
        .borrow_mut()
        .reported
        .insert(tab.id.clone(), tab.since.clone());
    if let Some(at) = tab.since.strip_prefix("turn:") {
        cx.state
            .borrow_mut()
            .turn_posted
            .insert(tab.id.clone(), at.parse().unwrap_or(0));
    }
    let waiting = tab.state == "waiting";
    // Where its kind goes; one turned off, or a turn not for you, still
    // counts as reported.
    let kind = if waiting {
        Kind::Prompts
    } else {
        Kind::Finished
    };
    let send = sending::send_now(cx, kind, tab.autopilot);
    let not_for_you = matches!(decided, Turn::Skip);
    if send == Send::Off || not_for_you {
        let why = if not_for_you {
            format!("not yours or no reply, {OTHER_TURNS} off")
        } else {
            format!("relay_send_{}", kind.name())
        };
        cx.log(&format!(
            "alert: {} {} not sent ({why})",
            label(tab.index, &tab.name),
            tab.state,
        ));
        // A full context is a kind of its own, warned of whatever the turn.
        if !waiting {
            let transcript = due.transcript.clone().or_else(|| tab.transcript.clone());
            // Its bookkeeping kept whatever is sent, and a thread made
            // only for a warning that goes out.
            let context = tabs::context_of(&cx.paths, transcript.as_deref())
                .filter(|c| super::followups::context_due(cx, c));
            if let Some(context) = context
                && sending::send_now(cx, Kind::Context, tab.autopilot) != Send::Off
            {
                match home_of(cx, tab).await {
                    Ok(home) => {
                        super::followups::post_context_warning(cx, tab, &context, home.as_deref())
                            .await
                    }
                    // No thread to warn in: warned of on a later turn.
                    Err(e) => {
                        cx.state
                            .borrow_mut()
                            .context_warned
                            .shift_remove(&context.session);
                        cx.log(&format!("context warning failed: {e}"));
                    }
                }
            }
        }
        return;
    }
    let what = if waiting {
        "is **waiting on you**"
    } else {
        "has finished"
    };
    let notice = tab_notice(
        &tab.name,
        if waiting {
            "waiting on you"
        } else {
            "finished"
        },
    );
    let turn = due
        .turn
        .clone()
        .unwrap_or_else(|| tabs::last_turn(cx, &tab.id, None));
    // A wait gets its options as buttons; a finished turn, what you'd send
    // next.
    let found = waiting
        .then(|| crate::agent::screen::options_in(&tabs::screen(cx, &tab.id)))
        .flatten();
    // queue-and-clean's push question, asked as board 51 draws it.
    let push = found.as_ref().and_then(super::landing::push_question);
    let shown = match &found {
        Some(f) if push.is_some() => super::landing::push_text(f, tab.landing.as_ref()),
        Some(f) => format!("\n\n{}", tabs::prompt_text(f)),
        None if waiting => tabs::on_screen(cx, &tab.id, &turn),
        None => String::new(),
    };
    let buttons = match (&found, &push) {
        (Some(f), Some(q)) => super::landing::push_buttons(tab, f, q),
        (Some(f), None) => option_buttons(tab, f),
        (None, _) if tab.state == "done" => turn_buttons(tab),
        (None, _) => Vec::new(),
    };
    let transcript = due.transcript.clone().or_else(|| tab.transcript.clone());
    let result: anyhow::Result<()> = async {
        let home = home_of(cx, tab).await?;
        let target = Target {
            window: tab.id.clone(),
            pid: tab.pid.clone(),
            index: tab.index,
            name: tab.name.clone(),
            thread: home.clone(),
            closed: false,
        };
        let context = tabs::context_of(&cx.paths, transcript.as_deref());
        let own_thread = in_own_thread(cx, &tab.id, home.as_deref(), false);
        // A prompt's buttons carry their own instruction, and its alert
        // leaves out your own prompt.
        let (turn, reply_here) = if found.is_some() {
            (tabs::unquoted(&turn), "")
        } else {
            (turn, " Reply here to answer it.")
        };
        // A finished turn in its tab's own thread, whose header already names
        // the tab, leads with its reply; a wait still says what it waits on.
        let who = if own_thread {
            "Claude".to_string()
        } else {
            format!("**Tab {}, {}**", tab.index, tab.name)
        };
        let heading = if own_thread && !waiting {
            "Finished.".to_string()
        } else {
            format!("🤖 {who} {what}.{reply_here}")
        };
        // The push question is the question alone, what it asks its heading.
        let text = match &push {
            Some(q) => format!("🤖 {who} asks: **{}**\n{shown}", q.asks),
            None => format!(
                "{heading}\n\n{turn}{shown}{}",
                context_footer(context.as_ref())
            ),
        };
        if found.is_some() {
            settle_choice(cx, &tab.id, PROMPT_GONE, None).await;
        }
        let ts = post(
            cx,
            &text,
            home.as_deref(),
            PostOpts::buttons(buttons.clone()).notice(notice.clone()),
        )
        .await?;
        cx.state
            .borrow_mut()
            .alerts
            .insert(ts.clone(), target.clone());
        if found.is_some() {
            offer_choice(cx, &tab.id, "wait", &ts, &text);
        }
        // The answers you'd likely tap, added when Haiku has read the turn.
        if tab.state == "done" {
            let said = due
                .said
                .clone()
                .or_else(|| transcript.as_deref().and_then(tabs::last_said));
            super::quickreplies::offer_quick_replies(cx, tab, &ts, said);
        }
        // Images the turn made go under it.
        let under = home.clone().unwrap_or_else(|| ts.clone());
        super::files::share_media(cx, transcript.as_deref(), &under).await;
        warn_context(cx, tab, context.as_ref(), Some(&under)).await;
        let sent = Sent {
            kind,
            tab: Some((tab.index, tab.name.clone())),
            autopilot: tab.autopilot,
            notified: false,
        };
        sending::record(cx, &sent);
        // The line mentioning you, which notifies you, as its kind says.
        if send == Send::Notify {
            let (id, since) = (tab.id.clone(), tab.since.clone());
            let still: Box<dyn Fn(&Relay) -> bool> = Box::new(move |cx: &Relay| {
                tabs::tab(cx, &id).is_some_and(|t| t.state == "waiting" && t.since == since)
            });
            notify(
                cx,
                format!("🤖 **Tab {}, {}** {what}.", tab.index, tab.name),
                notice,
                home.clone(),
                target,
                if found.is_some() {
                    buttons.clone()
                } else {
                    Vec::new()
                },
                "wait",
                still,
                sent,
            )
            .await?;
        }
        cx.log(&format!(
            "alert: {} {}",
            label(tab.index, &tab.name),
            tab.state
        ));
        Ok(())
    }
    .await;
    if let Err(e) = result {
        cx.state.borrow_mut().reported.shift_remove(&tab.id);
        cx.log(&format!("alert failed: {e}"));
    }
}

/// A tab with no state showing a dialog is waiting on you too, once per
/// dialog.
async fn dialogs(cx: &Cx, tabs: &[Tab]) {
    for tab in tabs.iter().filter(|t| t.state == "idle") {
        if cx.state.borrow().following.contains_key(&tab.id) {
            continue;
        }
        let now = util::now_ms();
        let checked = cx
            .mem
            .borrow()
            .alerts
            .dialog_checked
            .get(&tab.id)
            .copied()
            .unwrap_or(0);
        if now - checked < DIALOG_CHECK_MS {
            continue;
        }
        cx.mem
            .borrow_mut()
            .alerts
            .dialog_checked
            .insert(tab.id.clone(), now);
        let Some(dialog) = crate::agent::screen::dialog_in(&tabs::screen(cx, &tab.id)) else {
            let was_dialog = cx
                .state
                .borrow()
                .reported
                .get(&tab.id)
                .is_some_and(|r| r.starts_with("dialog:"));
            if was_dialog {
                cx.state.borrow_mut().reported.shift_remove(&tab.id);
            }
            if cx.state.borrow().choices.contains_key(&tab.id) {
                settle_choice(cx, &tab.id, PROMPT_GONE, None).await;
            }
            continue;
        };
        let key = format!(
            "dialog:{}",
            dialog
                .options
                .iter()
                .map(|o| o.label.as_str())
                .collect::<Vec<_>>()
                .join("|")
        );
        if cx.state.borrow().reported.get(&tab.id) == Some(&key) {
            continue;
        }
        cx.state
            .borrow_mut()
            .reported
            .insert(tab.id.clone(), key.clone());
        let result: anyhow::Result<()> = async {
            let home = home_of(cx, tab).await?;
            let target = Target {
                window: tab.id.clone(),
                pid: tab.pid.clone(),
                index: tab.index,
                name: tab.name.clone(),
                thread: home.clone(),
                closed: false,
            };
            let who = if in_own_thread(cx, &tab.id, home.as_deref(), false) {
                "Claude".to_string()
            } else {
                format!("**Tab {}, {}**", tab.index, tab.name)
            };
            let text = format!(
                "🤖 {who} is showing a dialog before its session starts, **waiting on you**:\n\n{}",
                tabs::prompt_text(&dialog.as_prompt())
            );
            settle_choice(cx, &tab.id, PROMPT_GONE, None).await;
            let notice = tab_notice(&tab.name, "showing a dialog, waiting on you");
            let ts = post(
                cx,
                &text,
                home.as_deref(),
                PostOpts::buttons(dialog_buttons(tab, &dialog)).notice(notice.clone()),
            )
            .await?;
            cx.state
                .borrow_mut()
                .alerts
                .insert(ts.clone(), target.clone());
            offer_choice(cx, &tab.id, "dialog", &ts, &text);
            let send = sending::send_now(cx, Kind::Dialogs, tab.autopilot);
            let sent = Sent {
                kind: Kind::Dialogs,
                tab: Some((tab.index, tab.name.clone())),
                autopilot: tab.autopilot,
                notified: false,
            };
            sending::record(cx, &sent);
            let (id, wanted) = (tab.id.clone(), key.clone());
            if send == Send::Notify {
                notify(
                    cx,
                    format!(
                        "🤖 **Tab {}, {}** is showing a dialog, **waiting on you**.",
                        tab.index, tab.name
                    ),
                    notice,
                    home,
                    target,
                    dialog_buttons(tab, &dialog),
                    "dialog",
                    Box::new(move |cx: &Relay| {
                        cx.state.borrow().reported.get(&id) == Some(&wanted)
                    }),
                    sent,
                )
                .await?;
            }
            cx.log(&format!("alert: {} dialog", label(tab.index, &tab.name)));
            Ok(())
        }
        .await;
        if let Err(e) = result {
            cx.state.borrow_mut().reported.shift_remove(&tab.id);
            cx.log(&format!("dialog alert failed: {e}"));
        }
        cx.save();
    }
}

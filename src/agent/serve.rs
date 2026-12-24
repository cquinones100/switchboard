//! The agent state on the server: a hook marks its pane, focus clears what
//! you have seen, the keys walk to what needs you, and a second Claude in a
//! tab gets a tab of its own. What tmux/agent-state.sh did with tmux calls
//! (`set -p`, `display -p`, `list-panes`), done on the server's own model,
//! in the server task.
//!
//! Whether a pane runs Claude is read from its foreground processes and
//! Claude Code's session files, without starting a process. It is asked
//! only when a pane's state changes and a second after a focus, never on
//! every tool call, since most tool calls change nothing.

use crate::mux::native::wire::Notice;
use crate::mux::part::CtxExt;
use crate::settings::Key;
use std::time::{Duration, Instant};

use serde_json::Value;

use super::state::{QUESTION_KINDS, State};
use super::{hands_free, sessions};
use crate::mux::server::{ClientId, Event, Reply, Server};
use crate::mux::{PaneId, TabId};
use crate::sidebar::Sidebar;
use crate::sidebar::serve::Notices;
use crate::{settings, util};

/// A tab whose pane finished loading while you were elsewhere, by what
/// loaded ("Diff"), under Needs you until you go to it (`tab_ready`).
pub const TAB_READY: &str = "@tab_ready";
/// The notifications of those tabs, by their source.
pub const READY_SOURCE: &str = "ready";

/// How long a place must stay in front to count as visited: for a tab's
/// finished mark to count as seen (agent-state.sh's `AGENT_SEEN_DELAY`), and
/// for the place to join M-{ and M-}'s history (`mux::trail`). Passing over
/// a tab, as moving the sidebar's cursor does, leaves it.
pub const SEEN_DELAY: Duration = Duration::from_secs(1);

/// How often every pane is checked for a Claude that ended without saying
/// so, at most: each check reads every marked pane's processes, and holding
/// a key that switches tabs would otherwise check once per tab passed.
const SWEEP_EVERY: Duration = Duration::from_secs(1);

/// An option's value, read from the file now rather than from the cache:
/// these are read on rare events (a notification, a session starting, a
/// look at a tab), so a change made by hand applies at once.
fn setting(key: Key) -> Value {
    settings::setting(key).unwrap_or(Value::Null)
}

fn setting_on(key: Key) -> bool {
    setting(key) != Value::Bool(false)
}

impl Server {
    /// `hook <event> [--parked <pid>,...]`, the hook's JSON on stdin, from
    /// `switchboard hook`: marks the caller's pane, or with `--parked` the
    /// pane in front of the first of those Claude processes (a backgrounded
    /// conversation's tab). Always answers success, saying nothing but in a
    /// tab of autopilot's hands-free mode, where a question box or a turn
    /// ending on a question is answered for Claude Code to read
    /// (`hands_free_answer`).
    /// `context [<percent> [model]]`: the calling pane's statusline drew,
    /// saying how full its Claude's context is once that is known, which the
    /// tab's header shows. Says nothing back, as a hook doesn't.
    pub fn agent_context(&mut self, rest: &[String], caller: Option<PaneId>) -> Reply {
        if let Some(pane) = caller {
            self.agents.statusline_spoke(pane);
        }
        let (Some(pane), Some(used)) = (caller, rest.first().and_then(|u| u.parse::<f64>().ok()))
        else {
            return Reply::ok("");
        };
        let Some(tab) = self.panes.get(&pane).map(|s| s.tab) else {
            return Reply::ok("");
        };
        let context = super::Context {
            used: used.round().clamp(0.0, 100.0) as u8,
            model: rest[1..].join(" "),
        };
        if self.agents.set_context(pane, context) {
            self.redraw_tab(tab);
        }
        Reply::ok("")
    }

    pub fn agent_hook(
        &mut self,
        args: &[String],
        caller: Option<PaneId>,
        stdin: Option<&[u8]>,
    ) -> Reply {
        let payload = stdin
            .and_then(|b| serde_json::from_slice::<Value>(b).ok())
            .unwrap_or(Value::Null);
        let event = args.first().map(String::as_str).unwrap_or("");
        let parked: Vec<u32> = args
            .iter()
            .position(|a| a == "--parked")
            .and_then(|i| args.get(i + 1))
            .map(|list| {
                list.split(',')
                    .filter_map(|p| p.trim().parse().ok())
                    .collect()
            })
            .unwrap_or_default();
        let Some(pane) = caller.or_else(|| self.parked_pane(&parked)) else {
            return Reply::ok("");
        };
        // The coordinator's session is no tab's (src/coordinator).
        #[cfg(feature = "coordinator")]
        if self.part::<crate::coordinator::Coordinator>().is(pane) {
            return self.with(|c: &mut crate::coordinator::Coordinator, ctx| {
                c.hook(ctx, pane, event, &payload)
            });
        }
        let Some(tab) = self.panes.get(&pane).map(|s| s.tab) else {
            return Reply::ok("");
        };
        let mut hook = super::Hook::read(event, &payload);
        // The PRs a call opened or looked at, which the tab then follows.
        if hook.event == "PostToolUse" {
            self.follow_tab_prs(tab, super::prs::opened(&payload));
        }
        // Which hooks came, in what order and for which call, can't be read
        // back from anything else once a tab shows the wrong state.
        if settings::cached(Key::HOOK_LOG) == Some(Value::Bool(true)) {
            eprintln!(
                "agent hook {} {} {} call={} agent={} kind={}",
                hook.event,
                if hook.tool.is_empty() {
                    "-"
                } else {
                    &hook.tool
                },
                pane,
                if hook.call.is_empty() {
                    "-"
                } else {
                    &hook.call
                },
                if hook.agent.is_empty() {
                    "-"
                } else {
                    &hook.agent
                },
                if hook.kind.is_empty() {
                    "-"
                } else {
                    &hook.kind
                },
            );
        }
        let answer = if caller.is_some() && hook.agent.is_empty() {
            self.hands_free_answer(tab, &hook, &payload)
        } else {
            None
        };
        if answer.is_some() {
            // Answered for Claude, so it goes on working: a question denied
            // marks no wait, a stop blocked no finish.
            if hook.event == "Stop" {
                return Reply::ok(answer.unwrap_or_default());
            }
            hook.tool.clear();
            hook.wait.clear();
            hook.ask = None;
        }
        // A session that should draw Switchboard's statusline through the
        // plugin is watched until its statusline speaks (`statusline_tick`).
        if hook.agent.is_empty() {
            match hook.event.as_str() {
                "SessionStart" if hook.source != "compact" && setting_on(Key::PANE_STATUSLINE) => {
                    self.agents.watch_statusline(pane);
                }
                "Stop" => self.agents.statusline_turn_ended(pane, util::now_ms()),
                "SessionEnd" => self.agents.statusline_ended(pane),
                _ => {}
            }
        }
        // A prompt given in a tab whose work landed is new work, so the
        // landing no longer files it under Merged.
        if hook.event == "UserPromptSubmit"
            && hook.agent.is_empty()
            && let Some(t) = self.tabs.get_mut(&tab)
            && t.opts.remove(crate::sidebar::model::LANDED).is_some()
        {
            self.dirty_tab(tab);
        }
        let front = self.tab_in_front(tab);
        let now = util::now_secs();
        let changed = if hook.event == "Notification" {
            // Permission prompts and questions are Claude waiting on you. The
            // PermissionRequest hook has usually said so already, since this
            // one only comes once a prompt has waited about six seconds. In
            // auto mode it is this one that makes the request a wait. Once
            // the turn is over it is a late notice, unless a prompt still
            // shows (a background agent's, asked as the turn ended).
            QUESTION_KINDS.contains(&hook.kind.as_str()) && {
                // An MCP server's request has no other hook, and any prompt
                // shown after an answer is another's.
                let is_answered = self.agents.get(pane).is_some_and(|a| a.wait_answered);
                if hook.kind.starts_with("elicitation_") || is_answered && self.prompt_shown(pane) {
                    self.agents.wait_answered(pane, false);
                }
                let shown = self.agents.turn_over(pane) && self.prompt_shown(pane);
                self.agents.wait(pane, now, front, shown)
            }
        } else {
            self.agents.apply(pane, &hook, now, front)
        };
        // Begun while you look at its tab, a wait is seen already.
        if self.agents.state(pane) == Some(State::Waiting) {
            self.see_waits(tab);
        }
        if hook.event == "Notification" {
            let asks = QUESTION_KINDS.contains(&hook.kind.as_str())
                && self.agents.state(pane) == Some(State::Waiting);
            self.banner(tab, &hook.message, asks.then_some(pane));
        }
        if hook.agent.is_empty() {
            self.agents.heard(pane, &hook, util::now_ms());
        }
        // Where the conversation works now, which its Bash tool's `cd`
        // moves while Claude's own process stays where it started: the tab
        // is named from it at once (`pane_dir`). Not from a parked pane,
        // whose program in front is the one standing in for it. A session
        // ending forgets it, since a shell left in the same process group
        // (a pane command `sh -c 'claude; exec sh'`) goes on from its own.
        if hook.event == "SessionEnd" && caller.is_some() && hook.agent.is_empty() {
            if self.agents.forget_dir(pane) {
                self.name_tab(tab);
            }
        } else if caller.is_some()
            && hook.agent.is_empty()
            && let Some(dir) = payload
                .get("cwd")
                .and_then(Value::as_str)
                .filter(|d| d.starts_with('/'))
            && let Some(group) = self.panes.get(&pane).and_then(|s| s.pane.foreground_pgid())
            && self.agents.moved(pane, group, std::path::Path::new(dir))
        {
            self.name_tab(tab);
        }
        self.with(|h: &mut crate::history::Histories, ctx| h.hook(ctx, pane, &hook, &payload));
        self.part_mut::<crate::views::Views>()
            .links_hook(pane, &hook, &payload);
        if changed {
            // A tab finished or waiting on you wakes the coordinator, by
            // the state the hook gave it.
            #[cfg(feature = "coordinator")]
            if hook.agent.is_empty() {
                let state = self.agents.state(pane);
                self.with(|c: &mut crate::coordinator::Coordinator, ctx| {
                    c.tab_state(ctx, tab, state)
                });
            }
            // A pane that has gone back to a shell keeps no state, so a
            // session that died without SessionEnd leaves no mark behind.
            let panes = self.tab_panes(tab);
            self.sweep(&panes);
            self.redraw_tab(tab);
            // The first tab to wait on you, or to finish, while you look
            // elsewhere brings its tip on M-a, once.
            if !front {
                match self.agents.state(pane) {
                    Some(State::Waiting) => {
                        self.tip("waiting", None);
                    }
                    Some(State::Done) => {
                        self.tip("done", None);
                    }
                    _ => {}
                }
            }
        }
        if hook.event == "SessionStart" && hook.source != "compact" {
            // The first Claude to start in a worktree brings the tip on its
            // PR's keys, with GitHub on (agent-state.sh's SessionStart).
            if setting_on(Key::GITHUB) && !self.tip_was_seen("worktree") {
                let dir = payload
                    .get("cwd")
                    .and_then(Value::as_str)
                    .map(std::path::PathBuf::from)
                    .or_else(|| self.pane_dir(pane));
                if dir.is_some_and(|d| in_worktree(&d)) {
                    self.tip("worktree", None);
                }
            }
            self.one_claude(pane);
        }
        Reply::ok(answer.unwrap_or_default())
    }

    /// What a hook in a tab of autopilot's hands-free mode is answered
    /// with (src/agent/hands_free.rs): a question box denied unless marked
    /// always asked, a turn ending on a question blocked at most `NUDGES`
    /// times; nothing once the tab has pushed or landed, nor for anything
    /// else.
    fn hands_free_answer(
        &mut self,
        tab: TabId,
        hook: &super::Hook,
        payload: &Value,
    ) -> Option<String> {
        use crate::autopilot::{AUTOLAND, HANDS_FREE, LEFT, MERGED, NUDGED, PUSHED};
        let t = self.tabs.get_mut(&tab)?;
        // The setting read at the hook too, so turning it off counts at once.
        if t.opts.get(HANDS_FREE).is_none_or(|v| v != "1") || !setting_on(Key::AUTOPILOT_HANDSFREE)
        {
            return None;
        }
        // Never once landed: pushed (`@autopilot_pushed`, or
        // `@autopilot_autoland`, which a tab may carry from before), its PR merged
        // (`@autopilot_merged`) or back in the main clone
        // (`@autopilot_left`); what comes after, such as applying the
        // change, is asked as usual.
        if [LEFT, AUTOLAND, PUSHED, MERGED]
            .iter()
            .any(|m| t.opts.contains_key(*m))
        {
            return None;
        }
        let issue_tab = t.opts.contains_key(crate::autopilot::ISSUE);
        match hook.event.as_str() {
            "PreToolUse" if hook.tool == "AskUserQuestion" => {
                let place = self.decided_place(tab);
                if hands_free::always_asked(payload) {
                    let questions = hands_free::asked_questions(payload);
                    self.record_decided(place, hands_free::Change::TakeBack(questions));
                    return None;
                }
                let chosen = hands_free::choose(payload);
                let record = match (&place, issue_tab) {
                    (_, true) => hands_free::Record::Reply,
                    (Some(_), _) => hands_free::Record::Server,
                    (None, _) => hands_free::Record::Note,
                };
                let answer = hands_free::deny_question(&chosen, record);
                self.record_decided(place, hands_free::Change::Decide(chosen));
                // A GitHub issue's tab records on the issue only what
                // changes its plan, the questions marked `[plan]`.
                if let Some(issue) = self.tab_opt(tab, crate::autopilot::ISSUE) {
                    let lines = hands_free::plan_choices(payload)
                        .iter()
                        .map(|(q, c)| hands_free::decided_line(q, c))
                        .collect();
                    self.part_mut::<crate::autopilot::Autopilot>()
                        .write_decided(&issue, lines);
                }
                Some(answer)
            }
            "Stop" if hands_free::sends_back(payload) => {
                let nudged: u32 = t.opts.get(NUDGED).and_then(|n| n.parse().ok()).unwrap_or(0);
                if nudged >= hands_free::NUDGES {
                    return None;
                }
                t.opts.insert(NUDGED.into(), (nudged + 1).to_string());
                self.dirty_tab(tab);
                Some(hands_free::block_stop(if issue_tab {
                    hands_free::Record::Reply
                } else {
                    hands_free::Record::Note
                }))
            }
            _ => None,
        }
    }

    /// Where a hands-free tab's decided lines go, from its options; none
    /// for a tab with no item, or a GitHub issue's, whose Claude writes them.
    fn decided_place(&self, tab: TabId) -> Option<hands_free::Place> {
        use crate::autopilot::{ISSUE, ITEM, NOTE};
        if self.tab_opt(tab, ISSUE).is_some() {
            return None;
        }
        Some(hands_free::Place {
            notes: crate::notes::store::notes_dir(),
            plan: self.tab_opt(tab, crate::notes::serve::PLAN_NOTE),
            note_id: self.tab_opt(tab, NOTE),
            note: self.tab_opt(tab, "@tab_note"),
            item: self.tab_opt(tab, ITEM)?,
        })
    }

    /// Writes a change to a hands-free tab's decided lines off the task.
    fn record_decided(&self, place: Option<hands_free::Place>, change: hands_free::Change) {
        let Some(place) = place else {
            return;
        };
        // What was decided, said whole when it can't be written, since
        // Claude was told not to write it.
        let decided = match &change {
            hands_free::Change::Decide(chosen) => Some(
                chosen
                    .iter()
                    .map(|(q, c)| hands_free::decided_line(q, c))
                    .collect::<Vec<_>>()
                    .join("; "),
            ),
            hands_free::Change::TakeBack(_) => None,
        };
        let item = place.item.clone();
        self.in_background(
            move || hands_free::record(&place, &change),
            move |server, written| {
                let why = match written {
                    Ok(true) => return,
                    Ok(false) => "neither its plan nor its note holds the item".to_string(),
                    Err(e) => e.to_string(),
                };
                if let Some(decided) = decided {
                    server.say(
                        None,
                        &format!(
                            "Hands-free couldn't write what it decided for \"{item}\" ({why}): {decided}"
                        ),
                    );
                }
            },
        );
    }

    /// The pane in front of the first of these processes: the tab's parked
    /// Claude is the pane's program, or a program its shell started, in the
    /// process group in front on the pane's terminal.
    fn parked_pane(&self, pids: &[u32]) -> Option<PaneId> {
        pids.iter().find_map(|&pid| {
            let group = process_group(pid);
            self.panes
                .iter()
                .find(|(_, slot)| {
                    slot.pane.pid() == Some(pid)
                        || match group {
                            Some(g) => slot.pane.foreground_pgid() == Some(g),
                            None => slot.pane.foreground_pids().contains(&pid),
                        }
                })
                .map(|(id, _)| *id)
        })
    }

    /// Whether a tab is the one in front in a session someone is looking at:
    /// a terminal whose window said it is behind another shows its tab to
    /// nobody.
    pub(crate) fn tab_in_front(&self, tab: TabId) -> bool {
        self.frontend_looks_at(tab)
            || self.clients.values().any(|c| {
                c.native.is_none()
                    && self.front_tab(c) == Some(tab)
                    && !self.terminal_is_behind(c.id)
            })
    }

    /// Whether a terminal shows a tab, behind another window or not.
    pub(crate) fn terminal_shows(&self, tab: TabId) -> bool {
        let mut terminals = self.clients.values().filter(|c| c.native.is_none());
        terminals.any(|c| self.front_tab(c) == Some(tab))
    }

    /// Whether a client shows a tab, whoever looks at it: the app and a
    /// terminal keep theirs on the screen while another app has the focus.
    pub(crate) fn tab_on_screen(&self, tab: TabId) -> bool {
        self.tab_in_front(tab)
            || self
                .clients
                .values()
                .any(|c| self.front_tab(c) == Some(tab))
    }

    /// A tab's panes, a Claude parked behind the diff or lazygit included:
    /// the tab still shows what it is doing, and looking at the tab sees it
    /// finished, as looking at a tmux window did whatever was in front.
    pub(crate) fn tab_panes(&self, tab: TabId) -> Vec<PaneId> {
        self.panes_with_parked(tab)
    }

    /// Whether a pane runs Claude, by its program's name or a session file
    /// in front (tmux/claude-pane.sh, `sessions::pane_runs_claude`).
    pub fn runs_claude(&self, pane: PaneId) -> bool {
        self.panes.get(&pane).is_some_and(|slot| {
            sessions::pane_runs_claude(&sessions::sessions_dir(), slot.pane.program())
        })
    }

    /// A tab's state, as its mark shows it.
    pub fn tab_agent(&self, tab: TabId) -> Option<State> {
        self.agents.rollup(&self.tab_panes(tab))
    }

    /// Each tick: a watched pane whose Claude finished a turn a while ago and
    /// whose statusline never drew had Switchboard's skipped, by a plugin
    /// outside its tier (an administrator's) answering Claude Code's
    /// settings.read first. Said once a pane, while the settings still want
    /// it.
    pub fn statusline_tick(&mut self) {
        // Kept until someone is attached to be told, and while the settings
        // don't want it.
        if self.latest_client().is_none() || !settings::is_on(Key::PANE_STATUSLINE) {
            return;
        }
        let newly = self.agents.statusline_overdue(util::now_ms());
        if newly.is_empty() {
            return;
        }
        // Every tab found at once is named, since none is said again.
        let tabs: Vec<TabId> = newly
            .iter()
            .filter_map(|p| self.panes.get(p).map(|slot| slot.tab))
            .collect();
        let Some(&tab) = tabs.first() else {
            return;
        };
        let mut numbers: Vec<usize> = tabs.iter().map(|t| self.tab_number(*t)).collect();
        numbers.sort();
        numbers.dedup();
        let named = match numbers.as_slice() {
            [one] => format!("tab {one}"),
            [rest @ .., last] => format!(
                "tabs {} and {last}",
                rest.iter()
                    .map(usize::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            [] => return,
        };
        let text = format!(
            "Claude's statusline is off in {named}: a managed plugin answers Claude Code's settings before Switchboard's, so mission control's Usage view goes without its context and spend there."
        );
        let client = self
            .session_of_tab(tab)
            .and_then(|s| self.latest_client_of(&s.name));
        self.say(client, &text);
    }

    /// Whether any pane's statusline was skipped (`statusline_tick`), for
    /// `switchboard setup`'s report.
    pub fn statusline_skipped(&self) -> bool {
        self.agents.any_statusline_missing()
    }

    /// Each tick: a waiting pane whose turn is over (its Stop came, or
    /// Claude Code says its session is idle) and whose screen shows no
    /// prompt Claude draws (a permission, a question, a dialog), and isn't
    /// scrolled back, for a few seconds is done (`Agents::unprompted`), so a wait nothing keeps up
    /// leaves Needs you once seen. A pane whose program in front isn't
    /// Claude is left as it is, since its screen isn't Claude's.
    pub fn unprompted_tick(&mut self) {
        let now_ms = util::now_ms();
        let now = util::now_secs();
        for pane in self.agents.waiting() {
            let read = self.part::<Sidebar>().panes.get(&pane);
            let claude_in_front = read.is_some_and(|r| r.claude);
            let session_idle = read
                .and_then(|r| r.session.as_ref())
                .is_some_and(|s| s.idle_since.is_some());
            let turn_over = self.agents.turn_over(pane) || session_idle;
            // A wait already marked stays while its screen is scrolled back.
            let prompted = !claude_in_front
                || !turn_over
                || self.prompt_shown(pane)
                || self.scrolled_back(pane);
            let Some(tab) = self.panes.get(&pane).map(|slot| slot.tab) else {
                continue;
            };
            let front = self.tab_in_front(tab);
            if self.agents.unprompted(pane, prompted, now_ms, now, front) {
                self.redraw_tab(tab);
            }
        }
    }

    /// Whether a pane's screen shows a prompt Claude draws: a permission or
    /// a question, its cursor on a choice, an MCP server's input prompt, a
    /// dialog, or a prompt not read but ending in Claude Code's footer (an
    /// MCP server's input asking for typed fields).
    pub(crate) fn prompt_shown(&self, pane: PaneId) -> bool {
        use crate::agent::screen;
        self.panes.get(&pane).is_some_and(|slot| {
            let screen = slot.pane.text(0);
            screen::options_in(&screen)
                .is_some_and(|found| found.arrows || cursor_on_a_choice(&screen))
                || crate::agent::screen::dialog_in(&screen).is_some()
                || screen::footer_shown(&screen)
        })
    }

    /// Whether a pane's Claude is scrolled back in its fullscreen view, so
    /// a prompt it waits on may be out of sight below.
    pub(crate) fn scrolled_back(&self, pane: PaneId) -> bool {
        self.panes
            .get(&pane)
            .is_some_and(|slot| crate::agent::screen::scrolled_back(&slot.pane.text(0)))
    }

    /// A pane's record for `switchboard list`, or null.
    pub fn agent_json(&self, pane: PaneId) -> Value {
        self.agents
            .get(pane)
            .map(super::PaneAgent::json)
            .unwrap_or(Value::Null)
    }

    /// Every client of the tab's session draws again: its marks and counts
    /// are in the sidebar, whichever tab a client shows.
    pub(crate) fn redraw_tab(&mut self, tab: TabId) {
        if let Some(name) = self.session_of_tab(tab).map(|s| s.name.clone()) {
            self.dirty_session(&name);
        }
    }

    /// Drops the state of each of these panes no longer running Claude.
    /// Gives whether any changed.
    fn sweep(&mut self, panes: &[PaneId]) -> bool {
        let mut changed = false;
        for pane in panes {
            let held = self
                .agents
                .get(*pane)
                .is_some_and(|a| a.state.is_some() || a.context.is_some());
            if held && !self.runs_claude(*pane) {
                changed |= self.agents.drop_state(*pane);
            }
        }
        changed
    }

    /// The tab has been seen, by being in front or from away (`switchboard
    /// seen`, as the Slack relay says when a tab is opened from the phone):
    /// its finished panes, unless the done_clears setting keeps the mark
    /// until the next prompt, and a reminder come due is done with.
    pub fn mark_seen(&mut self, tab: TabId) {
        self.frontend_tab_seen(tab);
        if setting(Key::DONE_CLEARS) != "prompt" {
            let panes = self.tab_panes(tab);
            if self.agents.seen(&panes) {
                self.redraw_tab(tab);
            }
        }
        // A reminder come due (tmux/remind.sh) is done with once you are
        // at its tab.
        let now = util::now_secs();
        self.sidebar_hold_reminder_elsewhere(tab);
        if let Some(t) = self.tabs.get_mut(&tab)
            && t.opts
                .get("@remind_at")
                .and_then(|at| at.trim().parse::<i64>().ok())
                .is_some_and(|at| at <= now)
        {
            for option in ["@remind_at", "@remind_note", "@remind_said"] {
                t.opts.remove(option);
            }
            self.redraw_tab(tab);
        }
        // What it loaded is seen with it.
        if let Some(t) = self.tabs.get_mut(&tab)
            && t.opts.remove(TAB_READY).is_some()
        {
            self.ready_notices();
            self.redraw_tab(tab);
        }
    }

    /// What a tab's pane was loading is ready (`switchboard ready`, which
    /// the diff asks once its story is told or has failed under its
    /// cover): with the tab in front nowhere, the tab is under Needs you, saying "<what> ready",
    /// with a notification, until you go to it (`mark_seen`). A tab in
    /// front is left alone, since you are looking at it.
    pub fn tab_ready(&mut self, tab: TabId, what: &str) {
        if self.tab_in_front(tab) {
            return;
        }
        let Some(t) = self.tabs.get_mut(&tab) else {
            return;
        };
        t.opts.insert(TAB_READY.into(), what.to_string());
        self.ready_notices();
        self.redraw_tab(tab);
    }

    /// The notifications of the tabs marked ready, one a tab, each keeping
    /// the time it came at.
    pub(crate) fn ready_notices(&mut self) {
        let before = self
            .part::<Notices>()
            .list
            .get(READY_SOURCE)
            .cloned()
            .unwrap_or_default();
        let now = util::now_ms();
        let mut items = Vec::new();
        for s in &self.sessions {
            for tab in &s.tabs {
                let Some(what) = self.tabs.get(tab).and_then(|t| t.opts.get(TAB_READY)) else {
                    continue;
                };
                let id = format!("ready:{tab}");
                let time = before
                    .iter()
                    .find(|i| i.id == id)
                    .and_then(|i| i.time)
                    .or(Some(now));
                let name = self
                    .tabs
                    .get(tab)
                    .map(|t| t.display_name().to_string())
                    .unwrap_or_default();
                items.push(crate::items::Item {
                    id,
                    title: format!("{what} ready in tab {}", self.tab_number(*tab)),
                    detail: name,
                    time,
                    target: crate::items::Target::Tab(*tab),
                    ..Default::default()
                });
            }
        }
        if items != before {
            self.set_notices(READY_SOURCE, items);
        }
    }

    /// A "ready" notification dismissed: its tab's mark goes with it, so
    /// the tab leaves Needs you as it does once seen.
    pub(crate) fn ready_dismiss(&mut self, item: &crate::items::Item) {
        let crate::items::Target::Tab(tab) = item.target else {
            return;
        };
        if let Some(t) = self.tabs.get_mut(&tab)
            && t.opts.remove(TAB_READY).is_some()
        {
            self.redraw_tab(tab);
        }
        self.ready_notices();
    }

    /// A tab was focused: a second later, if it is still in front, it has
    /// been seen (the pane-focus-in hook's `agent-state.sh seen`).
    pub fn agent_focus(&mut self, tab: TabId) {
        self.send_later(SEEN_DELAY, Event::to::<Claudes>(tab));
    }

    /// A second after a tab was focused: still in front, its finished panes
    /// have been seen, unless the done_clears setting keeps the mark until
    /// the next prompt, and a reminder come due is done with. Then every
    /// marked pane, in every tab, is checked for a Claude that ended without
    /// saying so.
    pub fn agent_seen(&mut self, tab: TabId) {
        self.see_waits(tab);
        if self.tab_in_front(tab) {
            self.mark_seen(tab);
            // A tab of autopilot, landed and back in the main
            // clone, has been seen, so it closes once you leave it
            // (src/autopilot).
            if let Some(t) = self.tabs.get_mut(&tab)
                && t.opts.contains_key("@autopilot_left")
                && !t.opts.contains_key("@autopilot_seen")
            {
                t.opts.insert("@autopilot_seen".into(), "1".into());
            }
        }
        if self
            .agents
            .swept
            .is_some_and(|at| at.elapsed() < SWEEP_EVERY)
        {
            return;
        }
        self.agents.swept = Some(Instant::now());
        let panes = &self.panes;
        self.agents.retain(|p| panes.contains_key(&p));
        for pane in self.agents.marked() {
            if self.sweep(&[pane])
                && let Some(tab) = self.panes.get(&pane).map(|s| s.tab)
            {
                self.redraw_tab(tab);
            }
        }
    }

    /// A notification naming the tab, so you know where to go: the macOS
    /// app's while it is attached, with the answers of the wait in `asks`'s
    /// pane, else a banner (platform::notify), sent off the server task,
    /// since macOS's takes a process. None with the notifications setting
    /// off.
    fn banner(&self, tab: TabId, message: &str, asks: Option<PaneId>) {
        if !setting_on(Key::NOTIFICATIONS) {
            return;
        }
        if self.session_of_tab(tab).is_none() {
            return;
        }
        let title = self.notice_title(tab);
        let text = if message.is_empty() {
            "Claude Code needs your attention".to_string()
        } else {
            message.to_string()
        };
        let (ask, about) = asks.map(|pane| self.ask_of(pane)).unzip();
        let notice = Notice {
            title: title.clone(),
            text: match about.flatten() {
                Some(about) => format!("{text}\n{about}"),
                None => text.clone(),
            },
            tab: Some(tab),
            ask,
        };
        // Looked at in a frontend: told there as read, with no banner.
        if self.frontend_looks_at(tab) {
            self.frontend_told(&notice, None, true);
            return;
        }
        if self.tell_app(notice) {
            return;
        }
        if tokio::runtime::Handle::try_current().is_ok() {
            tokio::task::spawn_blocking(move || crate::platform::notify(&title, &text));
        }
    }

    /// One Claude to a tab (tmux/one-claude.sh): a session starting in a tab
    /// that already runs one moves to a tab of its own, since the sidebar,
    /// mission control, the Slack relay, M-c and the PR view's
    /// /resolve-conflicts each take a tab's Claude to be one pane. Claude Code's SessionStart hook can't refuse a
    /// session, so the pane is moved instead. Only a pane running Claude
    /// moves: a `claude -p` started elsewhere may carry a pane's
    /// SWITCHBOARD_PANE too.
    fn one_claude(&mut self, pane: PaneId) {
        if !self.runs_claude(pane) {
            return;
        }
        let Some(tab) = self.panes.get(&pane).map(|s| s.tab) else {
            return;
        };
        let other = self
            .tab_panes(tab)
            .into_iter()
            .any(|p| p != pane && self.runs_claude(p));
        if !other {
            return;
        }
        let session = self.session_of_tab(tab).map(|s| s.name.clone());
        match self.break_pane(pane) {
            Ok(_) => {
                // Said on a client showing that session, the one used last;
                // with none, to no one.
                if let Some(client) = session.and_then(|s| self.latest_client_of(&s)) {
                    self.say(
                        Some(client),
                        "That tab already had a Claude, so this session has a tab of its own.",
                    );
                }
            }
            Err(e) => eprintln!("one Claude to a tab: {e}"),
        }
    }

    /// M-a: the next tab that needs you, in the sidebar's order (its Needs
    /// you, then the notifications), as agent-state.sh's `next` walked the
    /// list the sidebar's daemon wrote: src/sidebar has the walk. Pressing
    /// it is learning it, so its tip isn't shown after.
    pub fn next_needs_you(&mut self, client: ClientId) {
        self.tip_seen("waiting");
        self.sidebar_next_needs_you(client);
    }

    /// M-A: the next idle tab, in the sidebar's Idle order (src/sidebar has
    /// the walk).
    pub fn next_idle(&mut self, client: ClientId) {
        self.sidebar_next_idle(client);
    }

    /// M-c: into the pane running Claude in this tab (tmux/claude-focus.sh),
    /// or, with none, saying so. With the diff in front, what its cursor is
    /// on (`diff_reference`) is pasted into that Claude's prompt first.
    pub fn focus_claude(&mut self, tab: TabId) {
        // Only one in the layout: a parked one is reached by quitting
        // what stands in its place.
        let shown = self.tabs.get(&tab).map(|t| t.layout.panes());
        let claude = shown
            .unwrap_or_default()
            .into_iter()
            .find(|p| self.runs_claude(*p));
        // Or one the app shows beside the tool in its place.
        let claude = claude.or_else(|| {
            let mut there = self
                .panes
                .iter()
                .filter(|(_, s)| s.tab == tab)
                .map(|(p, _)| *p);
            there.find(|p| self.is_beside_in_the_app(*p) && self.runs_claude(*p))
        });
        // Read before a diff standing in Claude's place is closed.
        let handed = self.diff_reference(tab, claude);
        match claude {
            Some(pane) => {
                if let Some(text) = handed {
                    self.press(pane, text);
                }
                self.focus_pane(pane)
            }
            None => {
                // M-c is the header's Claude key, so with the diff,
                // the PR or the ticket in Claude's place it closes that,
                // which gives Claude its place back (src/diff/in_place.rs);
                // a view beside the pane covers nothing, and stays.
                let in_place = self.tabs.get(&tab).map(|t| t.active).filter(|p| {
                    self.panes
                        .get(p)
                        .is_some_and(|s| s.opts.contains_key("@in_place"))
                        && self.parked_of(*p).is_some_and(|parked| self.parked(parked))
                });
                match in_place {
                    Some(tool) => {
                        let parked = self.parked_of(tool);
                        self.kill_pane(tool);
                        if let (Some(text), Some(pane)) = (handed, parked) {
                            self.press(pane, text);
                            self.focus_pane(pane);
                        }
                    }
                    None => self.say(None, "No Claude in this tab"),
                }
            }
        }
    }

    /// What the diff in front of `tab` says its cursor is on
    /// (`diff::HERE`), as what pastes it into the tab's Claude: `shown`,
    /// the Claude in the layout, else the one the diff stands in for. Only
    /// for a Claude at its prompt, neither working nor asking, in bracketed
    /// paste mode, so the reference's line breaks never send it.
    fn diff_reference(
        &self,
        tab: TabId,
        shown: Option<PaneId>,
    ) -> Option<Vec<super::screen::Press>> {
        use super::screen::{self, Press};
        let diff = self.tabs.get(&tab)?.active;
        let here = self.panes.get(&diff)?.opts.get(crate::diff::HERE)?;
        let here: switchboard_plugin_api::Here = serde_json::from_str(here).ok()?;
        let claude = shown.or_else(|| {
            self.parked_of(diff)
                .filter(|p| self.parked(*p) && self.runs_claude(*p))
        })?;
        let working = self
            .agents
            .get(claude)
            .is_some_and(|a| a.state == Some(State::Working));
        let slot = self.panes.get(&claude)?;
        let screen = slot.pane.text(60);
        let asking = super::screen::options_in(&screen).is_some()
            || super::screen::dialog_in(&screen).is_some();
        if working || asking || !slot.pane.modes().bracketed_paste {
            return None;
        }
        // On a line of its own after a draft, never joined to its last word;
        // in vim's Normal mode, whose cursor is on the draft's last letter,
        // with `a` after it rather than `i` before it.
        let draft = screen::draft_in(&slot.pane.text(0), &slot.pane.typed_text(0))
            .is_some_and(|d| !d.trim().is_empty());
        let text = here.text(slot.pane.cwd().as_deref());
        let mut presses = Vec::new();
        if screen::normal_mode(&slot.pane.text(0)) {
            presses.push(Press::Text(if draft { "a" } else { "i" }.into()));
        }
        presses.push(Press::Paste(if draft { format!("\n{text}") } else { text }));
        Some(presses)
    }

    /// M-y: the latest reply of the tab's Claude to the clipboard
    /// (tmux/reply-copy.sh), from any pane of the tab, the sidebar included:
    /// its Claude pane, as M-c finds it, or the one a tool standing in its
    /// place (M-d, lazygit) has parked, and that pane's transcript as the
    /// sidebar last found it, read from its end off the server's task
    /// (`sidebar::claude::last_reply`). A box says how many lines were
    /// copied, and that Claude is still working when it is, or that the tab
    /// has no Claude or no reply yet.
    pub fn copy_reply(&mut self, client: ClientId, tab: TabId) {
        let Some(pane) = self
            .panes_with_parked(tab)
            .into_iter()
            .find(|p| self.runs_claude(*p))
        else {
            self.say(Some(client), "No Claude in this tab");
            return;
        };
        let transcript = |server: &Server| {
            server
                .part::<Sidebar>()
                .panes
                .get(&pane)
                .and_then(|read| read.transcript.clone())
        };
        // A session started since the sidebar's last look is looked for now.
        if transcript(self).is_none() {
            self.sidebar_read();
        }
        let Some(file) = transcript(self) else {
            self.say(Some(client), "Couldn't find this tab's Claude session");
            return;
        };
        let working = self
            .agents
            .get(pane)
            .is_some_and(|a| a.state == Some(State::Working));
        self.off_task(
            client,
            move || crate::sidebar::claude::last_reply(&file),
            move |server, client, reply| {
                let Some(reply) = reply else {
                    server.say(Some(client), "Claude hasn't replied yet in this tab");
                    return;
                };
                server.to_clipboard(Some(client), &reply);
                let lines = reply.lines().count().max(1);
                let mut words = format!(
                    "Copied Claude's latest reply ({lines} line{})",
                    if lines == 1 { "" } else { "s" }
                );
                if working {
                    words.push_str(", written while it is still working");
                }
                server.say(Some(client), &words);
            },
        );
    }

    /// The tab marked to land without asking (`@land`) by its menu, after a
    /// yes naming what it skips and keeps, or no longer, asking nothing.
    pub fn toggle_land(&mut self, client: crate::mux::server::ClientId, tab: TabId) {
        use crate::mux::server::LAND;
        let Some(t) = self.tabs.get_mut(&tab) else {
            return;
        };
        if t.opts.get(LAND).is_some_and(|v| v == "1") {
            t.opts.remove(LAND);
            self.redraw_tab(tab);
            return;
        }
        let leak_checked = self
            .tabs
            .get(&tab)
            .map(|t| t.active)
            .and_then(|pane| self.pane_dir(pane))
            .is_some_and(|dir| crate::dev::is_switchboard_clone(&dir));
        let (question, list) = land_question(leak_checked);
        self.ask(
            client,
            crate::ui::Confirm::new(question).list(list),
            move |server, _, yes| {
                if yes && let Some(t) = server.tabs.get_mut(&tab) {
                    t.opts.insert(LAND.into(), "1".into());
                    server.redraw_tab(tab);
                }
            },
        );
    }

    /// M-f: pins the tab, or unpins it. A pin of its own, not Claude's
    /// "done": visiting the tab doesn't clear it, and the sidebar files it
    /// under Flagged, which M-a walks after Needs you. The first pin brings its tip.
    pub fn toggle_pin(&mut self, tab: TabId) {
        self.set_pin(tab, !self.is_flagged(tab));
    }

    /// Whether M-f has pinned the tab, which isn't its number's pin.
    pub fn is_flagged(&self, tab: TabId) -> bool {
        let opt = self.tabs.get(&tab).and_then(|t| t.opts.get("@pinned"));
        opt.is_some_and(|v| pinned(v))
    }

    /// The tab pinned or unpinned, as M-f does, whichever it was.
    pub fn set_pin(&mut self, tab: TabId, pin: bool) {
        let Some(t) = self.tabs.get_mut(&tab) else {
            return;
        };
        if pin {
            t.opts.insert("@pinned".into(), "1".into());
        } else {
            t.opts.remove("@pinned");
        }
        self.redraw_tab(tab);
        if pin {
            self.tip("pinned", None);
        }
    }

    /// A turn you interrupted, waiting on a request (denied, or Esc on it)
    /// or working, at `at_ms` (ms), read from the pane's transcript by the
    /// sidebar (`claude::Work::interrupted_at`), since no hook runs for it:
    /// the pane waiting or working since then or before goes idle, for the
    /// tab bar, the sidebar, M-a and the Slack relay, and one that has moved
    /// on since is left alone (`Agents::interrupted`). A Claude parked
    /// behind the diff or lazygit too, since its request can be denied from
    /// the Slack relay. Gives whether it changed.
    pub fn agent_interrupted(&mut self, pane: PaneId, at_ms: i64) -> bool {
        if !self.agents.interrupted(pane, at_ms) {
            return false;
        }
        if let Some(tab) = self.panes.get(&pane).map(|s| s.tab) {
            self.redraw_tab(tab);
        }
        true
    }

    /// Claude Code says the pane's session went idle at `at_ms` (ms), read
    /// from its session file by the sidebar (`claude::SessionRef::idle_since`):
    /// a pane still working from before then, its conversation silent since,
    /// goes idle (`Agents::went_idle`), for a turn that ended without a hook,
    /// such as a /compact you typed that failed or that you cancelled. Gives
    /// whether it changed.
    pub fn agent_went_idle(&mut self, pane: PaneId, at_ms: i64) -> bool {
        if !self.agents.went_idle(pane, at_ms) {
            return false;
        }
        if let Some(tab) = self.panes.get(&pane).map(|s| s.tab) {
            self.redraw_tab(tab);
        }
        true
    }

    /// Claude Code says the pane's session went busy at `at_ms` (ms), read
    /// from its session file by the sidebar (`claude::SessionRef::busy_since`),
    /// with no hook to say so: a `!` command typed to it, which works until
    /// the session goes idle again (`Agents::went_busy`). Gives whether it
    /// changed.
    pub fn agent_went_busy(&mut self, pane: PaneId, at_ms: i64) -> bool {
        if !self.agents.went_busy(pane, at_ms) {
            return false;
        }
        if let Some(tab) = self.panes.get(&pane).map(|s| s.tab) {
            self.redraw_tab(tab);
        }
        true
    }

    /// Claude Code says the pane's session stopped being busy at `at_ms`
    /// (ms), whatever it says instead: a `!` command's work ends
    /// (`Agents::shell_ended`). Gives whether it changed.
    pub fn agent_shell_ended(&mut self, pane: PaneId, at_ms: i64) -> bool {
        if !self.agents.shell_ended(pane, at_ms) {
            return false;
        }
        if let Some(tab) = self.panes.get(&pane).map(|s| s.tab) {
            self.redraw_tab(tab);
        }
        true
    }

    /// A question the pane's transcript shows unanswered, asked at `at`
    /// (ms), read by the sidebar (`claude::Turn::asks`): the pane waits on
    /// it, unless the conversation's own hooks have said more since
    /// (`Agents::asked`). For a question whose hook never reached the
    /// server, which would leave the tab looking busy while Claude waits on
    /// you. Gives whether it changed.
    pub fn agent_asked(&mut self, pane: PaneId, at: i64, call: &str, question: &str) -> bool {
        let Some(tab) = self.panes.get(&pane).map(|s| s.tab) else {
            return false;
        };
        let front = self.tab_in_front(tab);
        if !self
            .agents
            .asked(pane, at, call, question, util::now_secs(), front)
        {
            return false;
        }
        self.redraw_tab(tab);
        true
    }

    /// A permission request whose hook named no tool takes the words of
    /// the call the pane's transcript shows it stopped on (`Agents::name_wait`).
    /// Gives whether it changed.
    pub fn agent_name_wait(&mut self, pane: PaneId, call: &str, only: bool, words: &str) -> bool {
        if !self.agents.name_wait(pane, call, only, words) {
            return false;
        }
        if let Some(tab) = self.panes.get(&pane).map(|s| s.tab) {
            self.redraw_tab(tab);
        }
        true
    }

    /// One of a pane's `@agent_` options, for `show`; `None` for any other.
    pub fn agent_option(&self, pane: PaneId, name: &str) -> Option<Option<String>> {
        self.agents.option(pane, name)
    }

    /// Sets one of a pane's `@agent_` options, for `set` (land-lock marks
    /// its phase this way); `None` for any other option.
    pub fn set_agent_option(
        &mut self,
        pane: PaneId,
        name: &str,
        value: Option<&str>,
    ) -> Option<Result<(), String>> {
        let result = self
            .agents
            .set_option(pane, name, value, util::now_secs())?;
        if let Some(tab) = self.panes.get(&pane).map(|s| s.tab) {
            self.redraw_tab(tab);
        }
        Some(result)
    }
}

/// Whether a screen shows Claude Code's cursor, `❯`, on a numbered choice
/// (`❯ 1. Yes`) or a question's Submit row: what a prompt waiting on you has
/// and a numbered list in Claude's reply, or a draft typed under it, doesn't.
fn cursor_on_a_choice(screen: &str) -> bool {
    screen.lines().any(|line| {
        line.trim_start_matches([' ', '│', '┃'])
            .strip_prefix('❯')
            .map(str::trim_start)
            .is_some_and(|rest| {
                let after_number = rest.trim_start_matches(|c: char| c.is_ascii_digit());
                let numbered =
                    after_number.len() < rest.len() && after_number.starts_with(['.', ')']);
                numbered || rest.starts_with("Submit")
            })
    })
}

/// A process's group, one call to the kernel, so finding a parked Claude's
/// pane reads no pane's whole process list; `None` when it can't be read,
/// and the processes are read instead.
fn process_group(pid: u32) -> Option<u32> {
    let pid = libc::pid_t::try_from(pid).ok().filter(|p| *p > 0)?;
    // SAFETY: getpgid only reads the kernel's process table; a pid that
    // isn't there is an error, not undefined.
    let group = unsafe { libc::getpgid(pid) };
    u32::try_from(group).ok().filter(|g| *g > 0)
}

/// Whether an `@pinned` value is set, as tmux's `#{@pinned}` read it: not
/// empty and not 0.
fn pinned(value: &str) -> bool {
    !value.is_empty() && value != "0"
}

/// Whether a directory is in a worktree the worktree commands made, under a
/// repository's `.claude/worktrees/` (agent-state.sh's
/// `*/.claude/worktrees/*`).
fn in_worktree(dir: &std::path::Path) -> bool {
    dir.to_string_lossy().contains("/.claude/worktrees/")
}

/// The question before a tab's menu has it land without asking, naming
/// what it skips and what it keeps; leak-check only for Switchboard's own
/// repository (`leak_checked`, src/dev.rs), the one place it runs.
pub fn land_question(leak_checked: bool) -> (String, Vec<String>) {
    let (kept, asked) = if leak_checked {
        (
            "Kept: two clean review rounds of the change, and leak-check",
            "Asked after all: anything leak-check finds, an unclear conflict, a failure the branch didn't cause",
        )
    } else {
        (
            "Kept: two clean review rounds of the change",
            "Asked after all: an unclear conflict, a failure the branch didn't cause",
        )
    };
    (
        "Land this tab without asking?".into(),
        vec![
            "Skipped: the question before its first push and its PR, and medium review findings, settled as the review loop recommends (or, with its setting off, fixed) without asking, and the deploy-test approval after a merge where the repository has no deploy or test to wait for".into(),
            kept.into(),
            asked.into(),
        ],
    )
}

/// The agents' part: their state is the server's own (`Server::agents`),
/// so it keeps none, and ticks the statusline and the unprompted check, and
/// hears a tab focused `SEEN_DELAY` ago.
pub struct Claudes;

impl crate::mux::part::Part for Claudes {
    fn name(&self) -> &'static str {
        "the agents"
    }

    fn on_tick(&mut self, ctx: &mut dyn crate::mux::part::Ctx) {
        ctx.statusline_tick();
        ctx.unprompted_tick();
    }

    fn on_event(
        &mut self,
        ctx: &mut dyn crate::mux::part::Ctx,
        event: Box<dyn std::any::Any + Send>,
    ) {
        if let Ok(tab) = event.downcast::<TabId>() {
            ctx.agent_seen(*tab);
        }
    }

    fn stateless() -> Option<Self> {
        Some(Claudes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_prompt_has_the_cursor_on_a_choice_and_a_reply_s_list_has_none() {
        assert!(cursor_on_a_choice(
            "Do you want to proceed?\n❯ 1. Yes\n  2. No\n\nEsc to cancel"
        ));
        assert!(cursor_on_a_choice("│ ❯ 1. Yes │\n│   2. No  │"));
        assert!(cursor_on_a_choice("  1. [✔] A\n  2. [ ] B\n❯ Submit"));
        assert!(!cursor_on_a_choice(
            "⏺ Next:\n  1. Land it\n  2. Close the issue\n\n❯ 2 please\n"
        ));
        assert!(!cursor_on_a_choice(
            "⏺ Next:\n  1. Land it\n  2. Close the issue\n\n❯ \n  ? for shortcuts"
        ));
    }

    #[test]
    fn a_worktree_is_under_a_repositorys_claude_worktrees() {
        assert!(in_worktree(Path::new("/r/app/.claude/worktrees/eng-1-fix")));
        assert!(in_worktree(Path::new("/r/app/.claude/worktrees/eng-1/src")));
        assert!(!in_worktree(Path::new("/r/app/.claude")));
        assert!(!in_worktree(Path::new("/r/app")));
    }
}

//! What a native client shows outside its window: notifications in place of
//! the desktop's own, with a waiting Claude's answers on them, and the tabs
//! waiting on you, for its badge and its menu. All of it follows Settings'
//! `notifications`.
//!
//! A notice goes to one client, the one used last of those that said they
//! can show one (`FromNative::Notices`, sent as macOS allows it or not);
//! with none, whoever has the notice tells you another way (`tell_app`).
//!
//! An answer or a reply chosen on a notification may come long after it was
//! shown, so each names the prompt it was shown for and is refused once
//! another shows. Both go through the remote front-ends' own code
//! (src/remote/serve.rs), and one that couldn't be given is told in a notice
//! of its own, since the window may be behind everything.
//!
//! A reply is the question's own answer where it takes your words. Any other
//! prompt is declined with Esc, and the reply sent as a message once Claude's
//! prompt box is back, as Claude Code's "No, and tell Claude what to do
//! differently" does. An answer may bring the next of several questions,
//! which no hook tells of, so the screen is read again in a moment
//! (`Later::Next`).
//!
//! A permission has its answers only when the notification shows all it
//! would allow: a short Bash command, in the words of the very prompt an
//! answer goes to, since another request may have come after it. An edit's change,
//! a connector's input or a long command, which macOS cuts, is answered in
//! the tab, as mission control's menus leave them to it.
//!
//! A wait has been seen once its tab has been in front for a moment in a
//! window with the keys: a tab in front of an app behind the others hasn't.

use std::time::Duration;

use super::wire::{Answer, Ask, Notice, ToNative, Waiting, WaitingTab};
use super::{NativeClients, NativeEvent};
use crate::agent::{SEEN_DELAY, State, WaitKind, screen};
use crate::mux::proto::ServerMsg;
use crate::mux::server::{ClientId, Event, Reply, Server};
use crate::mux::{PaneId, TabId};
use crate::remote::protocol::How;
use crate::remote::serve::{Remote, Replied};
use crate::settings::{self, Key};

/// Who answered, as the server's log names it after "from your".
const APP: &str = "Mac app";

/// The most of what is asked a notification is sure to show whole.
const SHOWN_WHOLE: usize = 100;

/// How long an answer has to bring the next question.
const NEXT_QUESTION: Duration = Duration::from_secs(1);
/// How often, and how many times, a declined prompt is looked for before
/// the message after it is given up on.
const DECLINED_EVERY: Duration = Duration::from_millis(300);
const DECLINED_LOOKS: u32 = 20;

/// What is done in a moment, once a pane has taken what was pressed.
#[derive(Debug)]
pub enum Later {
    /// A tab whose wait came into sight.
    LookedAt(TabId),
    /// A prompt answered, by its id: the one it brought, if any, told.
    Next { pane: PaneId, answered: String },
    /// Your own answer ticked in a question of several: submitted.
    Submit {
        pane: PaneId,
        answered: String,
        from: String,
    },
    /// A prompt declined: `text` sent once it is gone.
    Message {
        pane: PaneId,
        text: String,
        looks: u32,
        from: String,
    },
}

fn later(event: Later) -> Event {
    Event::to::<NativeClients>(NativeEvent::Later(event))
}

/// Whether the app's notifications, badge and menu are on, read now as the
/// banner reads it.
fn notifications_on() -> bool {
    settings::setting(Key::NOTIFICATIONS) != Some(serde_json::Value::Bool(false))
}

impl Server {
    /// Sends a notice to the attached app: whether one that can show it is
    /// attached.
    pub(crate) fn tell_app(&self, notice: Notice) -> bool {
        let app = self
            .clients
            .values()
            .filter(|c| c.native.as_ref().is_some_and(|n| n.notices))
            .max_by_key(|c| c.activity);
        self.frontend_told(&notice, app.map(|c| c.activity), false)
            || app.is_some_and(|c| {
                let said = ToNative::Notice(notice);
                c.tx.send(ServerMsg::Native(said)).is_ok()
            })
    }

    /// `app-notice [-s source] text...`: the text shown by the attached app,
    /// refused where it wouldn't reach you: with none attached that can show
    /// it, with Settings' `notifications` off, and while you're away from the
    /// computer it is on.
    pub(crate) fn cmd_app_notice(&self, source: Option<&str>, text: &str) -> Result<Reply, String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("Usage: switchboard app-notice [-s source] <text>".into());
        }
        if !notifications_on() {
            return Err("notifications are off in Settings".into());
        }
        if self.away_now() {
            return Err("you're away from the computer".into());
        }
        let notice = Notice {
            title: source.unwrap_or("Switchboard").to_string(),
            text: text.to_string(),
            tab: None,
            ask: None,
        };
        if !self.tell_app(notice) {
            return Err("no app that can show it is attached".into());
        }
        Ok(Reply::ok(""))
    }

    /// What a waiting pane's notification offers, and the words it asks
    /// about, read off the prompt an answer would go to, so they can't be
    /// another request's: a permission's command, else the question.
    pub(crate) fn ask_of(&self, pane: PaneId) -> (Ask, Option<String>) {
        let found = self.part::<Remote>().prompt_of(self, pane);
        let agent_ask = self.agents.get(pane).and_then(|a| a.ask.as_ref());
        let permission = agent_ask.filter(|w| w.kind == WaitKind::Permission);
        let screen = self.panes.get(&pane).map(|slot| slot.pane.text(0));
        let command = found
            .as_ref()
            .and(screen.as_deref().and_then(screen::command_asked));
        let answers = match (&found, &command) {
            (Some(found), None) if self.asks_question(pane, found) => answers_of(found),
            (Some(found), Some(shown))
                if permission.is_some_and(|w| w.tool == "Bash" && shows_whole(&w.words, shown)) =>
            {
                let mut whole = found.clone();
                whole.options.retain(|o| !found.more.contains(&o.n));
                answers_of(&whole)
            }
            // What an MCP server asks for, its question read whole.
            (Some(found), None)
                if found.arrows && found.question.chars().count() <= SHOWN_WHOLE =>
            {
                answers_of(found)
            }
            _ => Vec::new(),
        };
        let about = match (&found, command) {
            (_, Some(shown)) => Some(shown.join("\n")),
            (Some(found), None) => Some(found.question.clone()),
            // The last hook's words may be of a request since answered.
            (None, None) => None,
        };
        let ask = Ask {
            pane,
            prompt: found.as_ref().map(screen::hash_of),
            answers,
        };
        (ask, about.filter(|words| !words.is_empty()))
    }

    /// Whether a pane's prompt is a question Claude asked, or a step of
    /// several, rather than something it wants allowed: as its hook told it
    /// too, since a command can draw a question's lines in its own prompt.
    fn asks_question(&self, pane: PaneId, found: &screen::Prompt) -> bool {
        let agent_ask = self.agents.get(pane).and_then(|a| a.ask.as_ref());
        // By its tool, as Claude Code may ask leave for the question too.
        agent_ask.is_some_and(|w| w.tool == "AskUserQuestion")
            && (found.free.is_some() || !found.steps.is_empty())
    }

    /// The title a tab's notifications have, as the banner's.
    pub(crate) fn notice_title(&self, tab: TabId) -> String {
        let name = self.tabs.get(&tab).map(|t| t.display_name().to_string());
        format!(
            "Claude Code: {}:{}",
            self.tab_number(tab),
            name.unwrap_or_default()
        )
    }

    /// A native client's window took the keys, or lost them; a terminal's
    /// too, as it reports it.
    pub(in crate::mux) fn window_focus(&mut self, id: ClientId, has: bool) {
        if let Some(pane) = self.typed_pane(id) {
            self.send_focus(pane, has);
        }
        let Some(c) = self.clients.get_mut(&id) else {
            return;
        };
        if let Some(n) = c.native.as_mut() {
            n.behind = !has;
        } else {
            let terminals = &mut self.part_mut::<NativeClients>().behind;
            let was_behind = terminals.remove(&id);
            terminals.extend((!has).then_some(id));
            // Back at the terminal, its tab is looked at again.
            let front = self.clients.get(&id).and_then(|c| self.front_tab(c));
            if let Some(tab) = front.filter(|_| has && was_behind) {
                self.agent_focus(tab);
            }
        }
    }

    /// Whether a terminal's window said it is without the keys; one that
    /// never reports its focus never is.
    pub(crate) fn terminal_is_behind(&self, id: ClientId) -> bool {
        self.part::<NativeClients>().behind.contains(&id)
    }

    /// Whether a tab is in front, with mission control closed over it, in a
    /// window that has the keys, as far as its terminal says.
    fn looked_at(&self, tab: TabId) -> bool {
        if self.frontend_looks_at(tab) {
            return true;
        }
        self.clients.values().any(|c| {
            c.native.is_none()
                && self.front_tab(c) == Some(tab)
                && !self.terminal_is_behind(c.id)
                && !self.mission_in_front(c.id)
        })
    }

    /// A tab's waits have been seen, when it is being looked at.
    pub(crate) fn see_waits(&mut self, tab: TabId) {
        if self.looked_at(tab) {
            self.waits_seen(tab);
        }
    }

    /// A tab's waits have been seen, here or from elsewhere.
    pub(crate) fn waits_seen(&mut self, tab: TabId) {
        let panes = self.tab_panes(tab);
        self.agents.waits_seen(&panes);
    }

    /// Tells the native clients what each draw may have changed for them:
    /// the browser views at rest, and the tabs waiting on you.
    pub(in crate::mux) fn tell_native_clients(&mut self) {
        self.rest_browser_views();
        if self.clients.values().all(|c| c.native.is_none()) {
            return;
        }
        let waiting = self.waiting_tabs();
        // A wait that came into sight, however it did (its window took the
        // keys, its tab the front, mission control closed), is seen once it
        // has been there a moment.
        if self.part::<NativeClients>().looking.is_none()
            && let Some(tab) = waiting
                .tabs
                .iter()
                .filter(|t| !t.seen)
                .map(|t| t.tab)
                .find(|tab| self.looked_at(*tab))
        {
            self.part_mut::<NativeClients>().looking = Some(tab);
            self.send_later(SEEN_DELAY, later(Later::LookedAt(tab)));
        }
        for c in self.clients.values_mut() {
            if let Some(n) = c.native.as_mut()
                && n.waiting.as_ref() != Some(&waiting)
            {
                n.waiting = Some(waiting.clone());
                let said = ToNative::Waiting(waiting.clone());
                let _ = c.tx.send(ServerMsg::Native(said));
            }
        }
    }

    /// The tabs whose Claude waits on you, by their numbers.
    fn waiting_tabs(&self) -> Waiting {
        if !settings::is_on(Key::NOTIFICATIONS) {
            return Waiting::default();
        }
        let mut tabs: Vec<WaitingTab> = Vec::new();
        for pane in self.agents.waiting() {
            let (Some(agent), Some(slot)) = (self.agents.get(pane), self.panes.get(&pane)) else {
                continue;
            };
            let id = slot.tab;
            if self.session_of_tab(id).is_none() {
                continue;
            }
            if agent.wait_answered {
                continue;
            }
            // Of two panes waiting in one tab, seen once both are.
            if let Some(tab) = tabs.iter_mut().find(|t| t.tab == id) {
                tab.seen &= agent.wait_seen;
                continue;
            }
            let name = self.tabs.get(&id).map(|t| t.display_name().to_string());
            tabs.push(WaitingTab {
                tab: id,
                number: self.tab_number(id),
                name: name.unwrap_or_default(),
                about: agent.wait.clone().unwrap_or_default(),
                seen: agent.wait_seen,
            });
        }
        tabs.sort_by_key(|t| t.number);
        Waiting { on: true, tabs }
    }

    /// A tab chosen in a notification or the menu, brought to the front.
    pub(super) fn native_open(&mut self, id: ClientId, tab: TabId) {
        if self.session_of_tab(tab).is_some() {
            self.native_front(id, super::wire::Window::Main);
            self.go_to_tab(id, tab);
        }
    }

    /// An answer chosen on a notification, for the prompt it was shown for.
    pub(super) fn native_answer(&mut self, pane: PaneId, prompt: String, reply: &str) {
        let how = How {
            from: Some(APP),
            expect: Some(&prompt),
            ..How::default()
        };
        match self.with(|r: &mut Remote, ctx| r.answer(ctx, pane, reply, false, how)) {
            Ok(_) => self.answered(pane, prompt),
            Err(why) => self.not_given(pane, "Your answer wasn't given", &why, None),
        }
    }

    /// A prompt's answer was given: its wait is over, and the next of several
    /// questions, which no hook tells of, is looked for.
    pub(in crate::mux) fn answered(&mut self, pane: PaneId, prompt: String) {
        self.agents.wait_answered(pane, true);
        self.next_later(pane, prompt);
    }

    /// A reply typed on a notification.
    pub(super) fn native_reply(&mut self, pane: PaneId, prompt: Option<String>, text: String) {
        if let Err(why) = self.reply_to(pane, prompt, &text, APP) {
            self.not_given(pane, "Your reply wasn't sent", &why, Some(&text));
        }
    }

    /// Words given for the prompt they were typed at, whichever way it takes
    /// them, with what follows once the pane has taken them.
    pub(in crate::mux) fn reply_to(
        &mut self,
        pane: PaneId,
        prompt: Option<String>,
        text: &str,
        from: &str,
    ) -> Result<(), String> {
        let expect = prompt.as_deref();
        let done = self.with(|r: &mut Remote, ctx| r.reply(ctx, pane, text, expect, from))?;
        let answered = prompt.unwrap_or_default();
        self.agents.wait_answered(pane, true);
        match done {
            Replied::Sent => {}
            Replied::Answered => self.next_later(pane, answered),
            Replied::Ticked => {
                self.send_later(
                    NEXT_QUESTION,
                    later(Later::Submit {
                        pane,
                        answered,
                        from: from.into(),
                    }),
                );
            }
            Replied::Declined => {
                let message = Later::Message {
                    pane,
                    text: text.to_string(),
                    looks: DECLINED_LOOKS,
                    from: from.into(),
                };
                self.send_later(DECLINED_EVERY, later(message));
            }
        }
        Ok(())
    }

    fn next_later(&self, pane: PaneId, answered: String) {
        self.send_later(NEXT_QUESTION, later(Later::Next { pane, answered }));
    }

    pub(crate) fn native_later(&mut self, event: Later) {
        match event {
            Later::LookedAt(tab) => {
                self.part_mut::<NativeClients>().looking = None;
                self.see_waits(tab);
            }
            Later::Next { pane, answered } => self.tell_next(pane, &answered),
            Later::Submit {
                pane,
                answered,
                from,
            } => {
                let how = How {
                    from: Some(&from),
                    ..How::default()
                };
                let ticking = self
                    .part::<Remote>()
                    .prompt_of(self, pane)
                    .is_some_and(|p| p.multi);
                if !ticking {
                    return self.next_later(pane, answered);
                }
                match self.with(|r: &mut Remote, ctx| r.answer(ctx, pane, "submit", false, how)) {
                    Ok(_) => self.next_later(pane, answered),
                    Err(why) => {
                        self.agents.wait_answered(pane, false);
                        self.not_given(pane, "Your answer wasn't submitted", &why, None);
                    }
                }
            }
            Later::Message {
                pane,
                text,
                looks,
                from,
            } => {
                let is_at_its_box = self.part::<Remote>().at_its_box(self, pane);
                if !is_at_its_box && looks > 0 {
                    let again = Later::Message {
                        pane,
                        text,
                        looks: looks - 1,
                        from,
                    };
                    return self.send_later(DECLINED_EVERY, later(again));
                }
                let how = How {
                    from: Some(&from),
                    ..How::default()
                };
                let sent = self.with(|r: &mut Remote, ctx| {
                    if is_at_its_box {
                        r.answer(ctx, pane, &text, true, how)
                    } else {
                        Err("its prompt box didn't come back".into())
                    }
                });
                if let Err(why) = sent {
                    self.agents.wait_answered(pane, false);
                    let what = "It was declined, but your reply wasn't sent";
                    self.not_given(pane, what, &why, Some(&text));
                }
            }
        }
    }

    /// The question an answer brought, told as the one before it was. A
    /// permission it brought has a hook of its own to tell it.
    fn tell_next(&mut self, pane: PaneId, answered: &str) {
        let Some(tab) = self.panes.get(&pane).map(|s| s.tab) else {
            return;
        };
        if self.agents.state(pane) != Some(State::Waiting) {
            return;
        }
        // The answer didn't take, or something else is asked, read or not,
        // or may be below a view scrolled up.
        if !self.prompt_shown(pane) && !self.scrolled_back(pane) {
            return;
        }
        self.agents.wait_answered(pane, false);
        self.see_waits(tab);
        let Some(found) = self.part::<Remote>().prompt_of(self, pane) else {
            return;
        };
        if screen::hash_of(&found) == answered || !self.asks_question(pane, &found) {
            return;
        }
        let (ask, about) = self.ask_of(pane);
        if !notifications_on() {
            return;
        }
        let notice = Notice {
            title: self.notice_title(tab),
            text: about.unwrap_or_default(),
            tab: Some(tab),
            ask: Some(ask),
        };
        if self.frontend_looks_at(tab) {
            self.frontend_told(&notice, None, true);
        } else {
            self.tell_app(notice);
        }
    }

    /// Says that what was chosen or typed on a notification went nowhere,
    /// with the words typed, which are nowhere else.
    fn not_given(&self, pane: PaneId, what: &str, why: &str, typed: Option<&str>) {
        // Its tab may have closed since.
        let tab = self.panes.get(&pane).map(|s| s.tab);
        let typed = typed.map(|t| format!("\nYou wrote: {t}"));
        let title = tab.map_or("Claude Code".into(), |tab| self.notice_title(tab));
        let text = format!("{what}: {why}{}", typed.unwrap_or_default());
        let notice = Notice {
            title: title.clone(),
            text: text.clone(),
            tab,
            ask: None,
        };
        // The app may have gone, or lost macOS's leave, since.
        if !self.tell_app(notice) {
            tokio::task::spawn_blocking(move || crate::platform::notify(&title, &text));
        }
    }
}

/// Whether a prompt's lines (`screen::command_asked`) are few enough for a
/// notification to show whole, and are the request the hook told of, a
/// command of one line.
fn shows_whole(command: &str, shown: &[String]) -> bool {
    let solid = |text: &str| -> String { text.split_whitespace().collect() };
    let length: usize = shown.iter().map(|l| l.chars().count()).sum();
    command.trim().lines().count() == 1
        && length <= SHOWN_WHOLE
        && solid(&shown.concat()).starts_with(&solid(command))
}

/// The answers a notification can give a prompt with one press: its options
/// but the one your own words replace, and none for a question of several
/// answers, where a press only ticks one.
fn answers_of(found: &screen::Prompt) -> Vec<Answer> {
    if found.multi {
        return Vec::new();
    }
    found
        .options
        .iter()
        .filter(|o| Some(o.n) != found.free)
        .map(|o| Answer {
            reply: o.n.to_string(),
            label: o.label.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn labels(screen: &str) -> Vec<String> {
        let found = screen::options_in(screen).expect("a prompt");
        answers_of(&found).into_iter().map(|a| a.label).collect()
    }

    #[test]
    fn a_question_offers_its_answers_but_your_own_and_none_to_tick() {
        let single = include_str!("../../agent/screens/claude-code-2.1.341/single-select.txt");
        assert_eq!(labels(single), ["Sidebar", "Top bar", "Single page"]);
        let review = include_str!(
            "../../agent/screens/claude-code-2.1.341/two-questions-submit-answered.txt"
        );
        assert_eq!(labels(review), ["Submit answers", "Cancel"]);
        let several = include_str!("../../agent/screens/claude-code-2.1.341/multi-select.txt");
        assert!(labels(several).is_empty());
    }

    #[test]
    fn a_command_is_shown_whole_when_it_is_short_and_the_one_told_of() {
        let shown = ["cargo test".to_string(), "Run the tests".to_string()];
        assert!(shows_whole("cargo test", &shown));
        assert!(!shows_whole("cargo run", &shown), "another request's");
        assert!(!shows_whole("", &shown));
        let two = ["cd build".to_string(), "rm -rf out".to_string()];
        assert!(!shows_whole("cd build\nrm -rf out", &two), "two lines");
        let long = format!("echo {}", "a".repeat(SHOWN_WHOLE));
        assert!(!shows_whole(&long, std::slice::from_ref(&long)));
    }
}

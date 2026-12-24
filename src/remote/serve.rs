//! What is done to a Claude pane from elsewhere: by the core protocol's
//! frontends, the phone app among them (src/mux/frontends/actions.rs), and
//! by the commands asked over the socket,
//! `prompt` (a Claude pane's waiting prompt, or the dialog it shows before
//! its session starts, as JSON), `answer` (an option
//! pressed, a dialog's option chosen, or a message typed, in a Claude
//! pane), `clear-draft` (a draft left in its prompt box cleared),
//! `kill-tab -s` (a Claude tab closed),
//! `remind` (a Claude tab's reminder set or cleared, as the workspace's
//! reminder box does), `pin` (a Claude tab pinned or unpinned, as M-f
//! does), `stop` (a working Claude's turn stopped with Esc),
//! `claude-screen` and `claude-keys` (a Claude pane's screen as drawn,
//! and keys pressed in it, src/remote/screen.rs) and
//! `claude-tab` (a tab opened in the background running Claude in a place,
//! src/remote/places.rs, worked out off the task), and the
//! server's log's line for what was done from elsewhere, with no
//! notification, since you know what you did and the tab shows it.
//!
//! A prompt is read and answered with mission control's own reader and
//! keys (`agent::screen`), so a front-end presses exactly what the
//! answer box would. The macOS app's notifications answer through the same
//! code (src/mux/native/notices.rs), with `reply` for words typed on one.
//! Nothing here reaches a pane that isn't running Claude: each command
//! refuses one.

use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tokio::sync::oneshot;

use super::places::{self, Known};
use super::protocol::How;
use crate::agent::screen::{self, Dialog, Prompt};
use crate::mission::remind;
use crate::mux::input::{Key, KeyCode, Mods};
use crate::mux::part::{Ctx, Part};
use crate::mux::server::{Answer, Event, Reply};
use crate::mux::{PaneId, TabId};
use crate::{settings, util};

/// The longest a message's words run in the log's line.
const SAID_WIDTH: usize = 80;

/// What the server is told once work for a remote command is done off its
/// task.
#[derive(Debug)]
pub enum RemoteEvent {
    /// An option run with no client whose work off the task is done: the
    /// server finishes it and answers.
    Finished(super::options::Finished),
    /// The Enter after text `claude-keys` typed, due now that Claude has
    /// had the time to take it in: pressed, and the asker answered.
    Enter {
        pane: PaneId,
        reply: oneshot::Sender<Answer>,
    },
    /// Where `claude-tab` opens a tab, or why it can't, worked out: the
    /// tab opened there and the asker answered.
    Placed {
        found: Result<(PathBuf, String), String>,
        prompt: String,
        from: String,
        /// Kept as the directory picked last (`work::recent`): one the
        /// list offered.
        keep: bool,
        reply: oneshot::Sender<Answer>,
    },
}

/// What `claude-keys` was asked to press.
pub(crate) struct KeysAsked {
    pub pane: PaneId,
    /// One key's name, or with `text` the words to type.
    pub words: Vec<String>,
    pub text: bool,
    /// Whether Enter follows the text, but for a number typed at a numbered
    /// menu.
    pub enter: bool,
    /// Who asked, for the log.
    pub from: Option<String>,
    /// When the asker gives it up, in milliseconds since the epoch.
    pub until: Option<i64>,
}

/// What a reply did (`Remote::reply`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Replied {
    /// Sent as a message.
    Sent,
    /// The question's answer.
    Answered,
    /// Ticked in a question of several answers, still to be submitted.
    Ticked,
    /// The prompt declined, the reply still to be sent.
    Declined,
}

/// `claude-tab`'s arguments: `-s <from>`, `-c <place>`, `-p <pane>` (the
/// pane the list of places was asked from), `-l` (the list itself, no
/// tab opened), `-a` (any place, the relay's) and the prompt after them.
struct ClaudeTab {
    from: String,
    place: String,
    pane: String,
    list: bool,
    anywhere: bool,
    /// Whether the place is remembered as a pick, one from the list always
    /// being.
    keep: bool,
    prompt: String,
}

const CLAUDE_TAB_USAGE: &str =
    "claude-tab -s <from> (-c <place> | -l) [-p <pane>] [-a] [-k] [--] [prompt]";

fn claude_tab_args(rest: &[String]) -> Result<ClaudeTab, String> {
    let mut asked = ClaudeTab {
        from: String::new(),
        place: String::new(),
        pane: String::new(),
        list: false,
        anywhere: false,
        keep: false,
        prompt: String::new(),
    };
    let mut words = rest.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-s" => asked.from = words.next().cloned().unwrap_or_default(),
            "-c" => asked.place = words.next().cloned().unwrap_or_default(),
            "-p" => asked.pane = words.next().cloned().unwrap_or_default(),
            "-l" => asked.list = true,
            "-a" => asked.anywhere = true,
            "-k" => asked.keep = true,
            "--" => {
                asked.prompt = words.cloned().collect::<Vec<_>>().join(" ");
                break;
            }
            _ => {
                asked.prompt = std::iter::once(word.clone())
                    .chain(words.cloned())
                    .collect::<Vec<_>>()
                    .join(" ");
                break;
            }
        }
    }
    if asked.from.is_empty() || (asked.place.trim().is_empty() && !asked.list) {
        return Err(format!("usage: switchboard {CLAUDE_TAB_USAGE}"));
    }
    Ok(asked)
}

/// A prompt as the phone reads it.
pub fn prompt_json(found: &Prompt) -> Value {
    json!({
        "id": screen::hash_of(found),
        "question": found.question,
        "options": found.options.iter().map(|o| json!({"n": o.n, "label": o.label, "checked": o.checked, "detail": o.detail})).collect::<Vec<_>>(),
        "multi": found.multi,
        "free": found.free,
        "cursor": match found.cursor {
            Some(screen::Cursor::Option(n)) => json!(n),
            Some(screen::Cursor::Submit) => json!("submit"),
            None => Value::Null,
        },
        "steps": found.steps.iter().map(|s| json!({"name": s.name, "answered": s.answered, "submit": s.submit})).collect::<Vec<_>>(),
        "shown": found.shown,
        "review": found.review.iter().map(|r| json!({"question": r.question, "answer": r.answer, "step": r.step})).collect::<Vec<_>>(),
    })
}

/// A dialog before the session starts as the phone reads it: a prompt of
/// one choice, its id the dialog's, marked `dialog`, so an answer to it is
/// sent as `answer -d`.
pub fn dialog_json(found: &Dialog) -> Value {
    let mut v = prompt_json(&found.as_prompt());
    v["dialog"] = json!(true);
    v
}

/// What a message said, cut to fit the log's line.
fn short(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= SAID_WIDTH {
        return line;
    }
    let cut: String = line.chars().take(SAID_WIDTH - 1).collect();
    format!("{cut}…")
}

/// The remote front-ends' commands on the server.
#[derive(Default)]
pub struct Remote;

impl Part for Remote {
    fn name(&self) -> &'static str {
        "the remote front-ends' protocol"
    }

    fn stateless() -> Option<Self> {
        Some(Remote)
    }

    fn on_event(&mut self, ctx: &mut dyn Ctx, event: Box<dyn std::any::Any + Send>) {
        if let Ok(event) = event.downcast::<RemoteEvent>() {
            self.event(ctx, *event);
        }
    }
}

impl Remote {
    /// Whether a pane runs Claude, as the sidebar last read it.
    fn remote_runs_claude(&self, ctx: &dyn Ctx, pane: PaneId) -> bool {
        ctx.sidebar_row(pane).is_some_and(|r| r.claude)
    }

    pub(crate) fn claude_pane(&self, ctx: &dyn Ctx, pane: PaneId) -> Result<(), String> {
        if self.remote_runs_claude(ctx, pane) {
            Ok(())
        } else {
            Err(format!("pane {pane} isn't running Claude"))
        }
    }

    /// The prompt a Claude pane shows, read off its screen.
    pub(crate) fn prompt_of(&self, ctx: &dyn Ctx, pane: PaneId) -> Option<Prompt> {
        let slot = ctx.pane(pane)?;
        let mut found = screen::options_in(&slot.pane.text(60))?;
        if !found.steps.is_empty() {
            screen::read_shown(&mut found, &slot.pane.styled_lines());
        }
        Some(found)
    }

    /// Whether a pane's Claude waits on you: marked waiting, or, in auto
    /// mode, asked a permission its Notification hook hasn't yet marked
    /// (`asked`), while the prompt is already on screen.
    pub(crate) fn asking(&self, ctx: &dyn Ctx, pane: PaneId) -> bool {
        ctx.agents().state(pane) == Some(crate::agent::State::Waiting)
            || ctx.agents().get(pane).is_some_and(|a| a.asked.is_some())
    }

    /// Whether a Claude pane shows something asked that the phone can't
    /// read: Claude Code's footer under a prompt, or a dialog, with no
    /// prompt read off its screen, so the phone offers its screen.
    pub(crate) fn unread(&self, ctx: &dyn Ctx, pane: PaneId) -> bool {
        self.prompt_of(ctx, pane).is_none()
            && (self.unread_prompt(ctx, pane) || self.dialog(ctx, pane).is_some())
    }

    /// The dialog a Claude pane shows before its session starts.
    fn dialog(&self, ctx: &dyn Ctx, pane: PaneId) -> Option<Dialog> {
        screen::dialog_in(&ctx.pane(pane)?.pane.text(0))
    }

    /// The dialog a Claude pane shows while no session is known for it:
    /// Claude Code writes its session file only once past the folder trust
    /// question, so a picker of the same shape in a running session (one
    /// with Enter to confirm) isn't taken for one.
    pub(crate) fn opening_dialog(&self, ctx: &dyn Ctx, pane: PaneId) -> Option<Dialog> {
        let session_known = ctx.sidebar_row(pane).is_some_and(|r| r.session.is_some());
        if session_known {
            return None;
        }
        self.dialog(ctx, pane)
    }

    /// Whether Claude's fullscreen view is scrolled back, so what it waits
    /// on is out of sight and a message's keys would reach it unseen.
    fn scrolled_back(&self, ctx: &dyn Ctx, pane: PaneId) -> bool {
        ctx.pane(pane)
            .is_some_and(|slot| screen::scrolled_back(&slot.pane.text(0)))
    }

    /// Whether a Claude pane's screen ends in Claude Code's footer under a
    /// prompt, read as one or not (an MCP server's input asking for typed
    /// fields).
    fn unread_prompt(&self, ctx: &dyn Ctx, pane: PaneId) -> bool {
        ctx.pane(pane)
            .is_some_and(|slot| screen::footer_shown(&slot.pane.text(0)))
    }

    /// What is typed and unsent in a Claude pane's prompt box.
    fn draft(&self, ctx: &dyn Ctx, pane: PaneId) -> Option<String> {
        let slot = ctx.pane(pane)?;
        screen::draft_in(&slot.pane.text(0), &slot.pane.typed_text(0))
    }

    /// `prompt`: the prompt the pane's Claude waits on as JSON, else the
    /// dialog it shows before its session starts (`dialog_json`, answered
    /// with `answer -d`), `null` with neither.
    pub(crate) fn prompt(&self, ctx: &dyn Ctx, pane: PaneId) -> Result<Reply, String> {
        self.claude_pane(ctx, pane)?;
        let found = match self.prompt_of(ctx, pane) {
            Some(found) => prompt_json(&found),
            None => self
                .opening_dialog(ctx, pane)
                .map_or(Value::Null, |d| dialog_json(&d)),
        };
        Ok(Reply::ok(format!("{found}\n")))
    }

    /// `answer`: `reply` pressed in the prompt the pane's Claude shows (an
    /// option's number or the start of its label, `submit`, or your own
    /// words where it takes them), or, with `message`, typed as a message to
    /// a Claude that shows none. `how.expect`, the prompt's id as `prompt`
    /// gave it (the hash of its question and options), refuses an answer
    /// meant for a prompt no longer showing, so a tap on a card a moment old
    /// never answers the next question. `how.step`, in place of a reply, steps
    /// over a prompt of several questions (`back`, `forward` or a step's
    /// name), pressing ← or → as Claude Code takes them. With `how.dialog` a dialog before
    /// the session starts is answered too, and with `how.after_draft` a
    /// message goes after a draft in the prompt box, as one prompt: the
    /// relay asks you about both first. `how.from` names who asked, for the
    /// log.
    pub(crate) fn answer(
        &mut self,
        ctx: &mut dyn Ctx,
        pane: PaneId,
        reply: &str,
        message: bool,
        how: How,
    ) -> Result<Reply, String> {
        if how.step.is_some() && (message || !reply.trim().is_empty()) {
            return Err("a step takes no reply or message".into());
        }
        self.claude_pane(ctx, pane)?;
        if message {
            self.takes_message(ctx, pane, how.after_draft, how.from)?;
        }
        let said = match (message, self.prompt_of(ctx, pane)) {
            (true, _) if reply.trim().is_empty() => return Err("nothing to send".into()),
            (true, _) => {
                ctx.type_into_claude(pane, screen::message_presses(reply));
                format!("Sent \"{}\"", short(reply))
            }
            // A dialog asked for is answered over a numbered list still on
            // the screen above it, which reads as a prompt too, unless the
            // answer names that prompt by its id.
            (false, ref found)
                if let Some(dialog) = self.dialog(ctx, pane).filter(|d| {
                    how.dialog && (found.is_none() || how.expect.is_none_or(|id| id == d.hash()))
                }) =>
            {
                if how.expect.is_some_and(|id| id != dialog.hash()) {
                    return Err("its dialog changed since: look at it again".into());
                }
                let picked = screen::chosen_option(&dialog.options, reply)
                    .ok_or_else(|| format!("\"{reply}\" isn't one of its options"))?;
                ctx.press(pane, dialog.presses(&picked));
                format!("Chose {}. {}", picked.n, picked.label)
            }
            (false, None) => return Err("its Claude isn't showing a prompt".into()),
            (false, Some(found)) if how.expect.is_some_and(|id| id != screen::hash_of(&found)) => {
                return Err("its prompt changed since: look at it again".into());
            }
            (false, Some(found)) if let Some(step) = how.step => {
                let (presses, said) = screen::step_presses(&found, &screen::StepTo::parse(step))?;
                ctx.press(pane, presses);
                said
            }
            (false, Some(found)) => {
                let a = screen::answer_for(&found, reply)
                    .ok_or_else(|| format!("\"{reply}\" isn't one of its options"))?;
                ctx.press(pane, screen::presses(&found, &a));
                screen::answer_said(&a)
            }
        };
        if let Some(from) = how.from
            && let Some(tab) = ctx.pane(pane).map(|slot| slot.tab)
        {
            self.did(ctx, from, tab, &short(&said));
        }
        Ok(Reply::ok(format!("{said}\n")))
    }

    /// Whether a pane's Claude takes a message now, else why not.
    pub(crate) fn takes_message(
        &self,
        ctx: &dyn Ctx,
        pane: PaneId,
        after_draft: bool,
        from: Option<&str>,
    ) -> Result<(), String> {
        let shows_prompt = self.prompt_of(ctx, pane).is_some();
        let is_unread = self.unread_prompt(ctx, pane);
        // A numbered list in a finished reply reads as options too, so a
        // message waits on a prompt only while its Claude is waiting, as
        // the drawer shows one and the relay reads one. Or, whatever the
        // tab's state, while Claude Code's footer is under it, since Enter
        // there answers it (an MCP server's input prompt drawn before its
        // Notification arrives).
        let waiting = self.asking(ctx, pane);
        if shows_prompt && (waiting || is_unread) {
            return Err("its Claude is showing a prompt: answer that first".into());
        }
        if !shows_prompt && waiting && self.scrolled_back(ctx, pane) {
            return Err(
                "its Claude's view is scrolled up past what it waits on: scroll it down at the computer".into(),
            );
        }
        // The folder trust dialog before its session starts, which Enter
        // would confirm unseen, is answered as one, its footer read as an
        // unread prompt's otherwise.
        if self.opening_dialog(ctx, pane).is_some() {
            return Err(
                "its Claude is showing a dialog before it starts: answer that first".into(),
            );
        }
        if !shows_prompt && is_unread {
            return Err(format!(
                "its Claude is showing a prompt the phone can't read: answer it at the computer{}",
                on_its_screen(from)
            ));
        }
        // A picker of a dialog's shape in a running session, which Enter
        // would confirm unseen, and a draft in its prompt box, which would
        // go with the words, are left for the computer, as mission control's
        // answer box leaves them.
        if self.dialog(ctx, pane).is_some() {
            return Err(format!(
                "its Claude is showing a dialog: answer it at the computer{}",
                on_its_screen(from)
            ));
        }
        if !after_draft && self.draft(ctx, pane).is_some() {
            return Err(format!(
                "its Claude has a draft in its prompt box, which would go with this: send it or clear it at the computer{}",
                on_its_screen(from)
            ));
        }
        Ok(())
    }

    /// A reply typed away from the prompt it was asked for (`expect`, its
    /// id, none for one that couldn't be read), as the macOS app's
    /// notifications take one: the prompt's own answer where it takes your
    /// words, else the prompt declined with Esc for the reply to follow as
    /// a message (`Replied::Declined`), else, with nothing asked, the
    /// message. Refused once another prompt shows.
    pub(crate) fn reply(
        &mut self,
        ctx: &mut dyn Ctx,
        pane: PaneId,
        text: &str,
        expect: Option<&str>,
        from: &str,
    ) -> Result<Replied, String> {
        self.claude_pane(ctx, pane)?;
        if text.trim().is_empty() {
            return Err("nothing to send".into());
        }
        if self.scrolled_back(ctx, pane) {
            return Err(
                "its Claude's view is scrolled up past what it waits on: scroll it down at the computer".into(),
            );
        }
        if !self.asking(ctx, pane) || self.at_its_box(ctx, pane) {
            let how = How {
                from: Some(from),
                ..How::default()
            };
            return self
                .answer(ctx, pane, text, true, how)
                .map(|_| Replied::Sent);
        }
        let found = self.prompt_of(ctx, pane);
        if found.as_ref().map(screen::hash_of).as_deref() != expect {
            return Err("its prompt changed since: look at it again".into());
        }
        let (presses, said, replied) = match found {
            Some(found) if found.free.is_some() => {
                let answer = screen::Answer::Free(text.trim().to_string());
                let replied = if found.multi {
                    Replied::Ticked
                } else {
                    Replied::Answered
                };
                let presses = screen::presses(&found, &answer);
                (presses, screen::answer_said(&answer), replied)
            }
            _ => (
                vec![screen::Press::Key(Key::new(KeyCode::Esc, Mods::NONE))],
                "Declined".to_string(),
                Replied::Declined,
            ),
        };
        ctx.press(pane, presses);
        if let Some(tab) = ctx.pane(pane).map(|slot| slot.tab) {
            self.did(ctx, from, tab, &short(&said));
        }
        Ok(replied)
    }

    /// Whether a pane's Claude is at its prompt box, asking nothing.
    pub(crate) fn at_its_box(&self, ctx: &dyn Ctx, pane: PaneId) -> bool {
        ctx.pane(pane)
            .is_some_and(|slot| screen::shows_prompt_box(&slot.pane.text(0)))
            && !self.unread_prompt(ctx, pane)
            && self.dialog(ctx, pane).is_none()
    }

    /// Why a pane's screen and keys are refused: Settings' `phone_screen`
    /// off, or a pane not running Claude, read from the pane's program on
    /// each ask rather than the sidebar's last read, so a key that ended
    /// Claude a moment ago leaves no shell to type in.
    fn screen_refused(&self, ctx: &dyn Ctx, pane: PaneId) -> Result<(), String> {
        if !settings::is_on(settings::Key::PHONE_SCREEN) {
            return Err("a tab's screen on the phone is off in Settings".into());
        }
        let gone = "its Claude isn't running in the pane any more".to_string();
        self.claude_pane(ctx, pane).map_err(|_| gone.clone())?;
        if !ctx.runs_claude(pane) {
            return Err(gone);
        }
        Ok(())
    }

    /// `claude-screen`: a Claude pane's screen as it is drawn at the
    /// computer, in its colors with the cursor, as JSON
    /// (`remote::screen::json_of`), at the pane's own size.
    pub(crate) fn screen(&self, ctx: &dyn Ctx, pane: PaneId) -> Result<Reply, String> {
        self.screen_refused(ctx, pane)?;
        let slot = ctx.pane(pane).ok_or("the pane is gone")?;
        let (cols, rows) = slot.pane.size();
        let area = ratatui::layout::Rect::new(0, 0, cols, rows);
        let mut buf = ratatui::buffer::Buffer::empty(area);
        // The live screen, so a view scrolled back at the computer neither
        // freezes the phone's nor moves.
        let view = crate::mux::pane::PaneView {
            focused: true,
            dim: false,
            live: true,
        };
        let cursor = slot.pane.render(&mut buf, area, &view);
        // The colors the pane's program is told the terminal draws in: its
        // palette for the ANSI colors, and its text and background for the
        // cells left in them, a light terminal's too.
        let colors = ctx.pane_colors();
        let mut screen = super::screen::json_of(&buf, cursor, &colors);
        let hex = |c: Option<alacritty_terminal::vte::ansi::Rgb>| {
            c.map(|c| format!("#{:02x}{:02x}{:02x}", c.r, c.g, c.b))
        };
        screen["fg"] = serde_json::json!(hex(colors.fg));
        screen["bg"] = serde_json::json!(hex(colors.bg));
        // The computer's clock, by which a front-end says when it gives up
        // on a press (`claude-keys -u`).
        screen["now"] = serde_json::json!(crate::util::now_ms());
        Ok(Reply::ok(format!("{screen}\n")))
    }

    /// `claude-keys`: keys pressed in a Claude pane by name, or text typed
    /// as it is, with Enter after it when asked (`KeysAsked::enter`). The
    /// Enter is pressed once Claude has had the time to take the text in,
    /// and the asker answered only then, so what it presses next lands
    /// after it.
    pub(crate) fn keys_asked(
        &mut self,
        ctx: &mut dyn Ctx,
        asked: &KeysAsked,
        reply: oneshot::Sender<Answer>,
    ) {
        match self.keys(ctx, asked) {
            Ok(true) => ctx.send_later(
                std::time::Duration::from_millis(screen::PASTE_SETTLE_MS),
                Event::to::<Remote>(RemoteEvent::Enter {
                    pane: asked.pane,
                    reply,
                }),
            ),
            Ok(false) => {
                let _ = reply.send(Answer::Reply(Reply::ok("")));
            }
            Err(why) => {
                let _ = reply.send(Answer::Reply(Reply::fail(why)));
            }
        }
    }

    /// The keys asked for pressed, written in the server's log without what
    /// was typed: whether an Enter is to follow them.
    fn keys(&mut self, ctx: &mut dyn Ctx, asked: &KeysAsked) -> Result<bool, String> {
        let pane = asked.pane;
        if asked.until.is_some_and(|ms| crate::util::now_ms() > ms) {
            return Err("too late to press: the one who asked gave up on it".into());
        }
        if asked.enter && !asked.text {
            return Err("-e presses Enter after text typed with -l".into());
        }
        self.screen_refused(ctx, pane)?;
        let presses = super::screen::keys_of(&asked.words, asked.text)?;
        // As keys sent to a pane do, a view scrolled back (copy mode) ends
        // and comes back down to what the keys reach.
        ctx.leave_copy(pane);
        let submits = asked.enter && !self.picks_by_number(ctx, pane, &asked.words.join(" "));
        if submits {
            ctx.type_into_claude(pane, presses);
        } else {
            ctx.press(pane, presses);
        }
        if let Some(from) = &asked.from
            && let Some(tab) = ctx.pane(pane).map(|slot| slot.tab)
        {
            self.did(ctx, from, tab, "Pressed keys on its screen");
        }
        Ok(submits)
    }

    /// Whether `text` is a number typed at a numbered menu, which most take
    /// at once, so an Enter after it would answer whatever comes next. One
    /// scrolled out of sight counts, while its Claude waits on you.
    fn picks_by_number(&self, ctx: &dyn Ctx, pane: PaneId, text: &str) -> bool {
        let text = text.trim();
        let is_number = !text.is_empty() && text.chars().all(|c| c.is_ascii_digit());
        is_number
            && (self.prompt_of(ctx, pane).is_some()
                || ctx
                    .pane(pane)
                    .is_some_and(|slot| screen::numbered_menu_shown(&slot.pane.text(0)))
                || (self.asking(ctx, pane) && self.scrolled_back(ctx, pane)))
    }

    /// `kill-tab -s from`: the tab of a pane running Claude closed for
    /// `from` (the phone, which asks first), written in the server's log
    /// as answering and messaging are; refused for a pane not running
    /// Claude, as they are.
    pub(crate) fn close(
        &mut self,
        ctx: &mut dyn Ctx,
        pane: PaneId,
        from: &str,
    ) -> Result<Reply, String> {
        self.claude_pane(ctx, pane)?;
        let tab = ctx.panes()[&pane].tab;
        Ok(self.close_tab(ctx, tab, from))
    }

    /// Any tab closed, for `from`.
    pub(crate) fn close_tab(&mut self, ctx: &mut dyn Ctx, tab: TabId, from: &str) -> Reply {
        let n = ctx.tab_number(tab);
        let name = ctx
            .tab(tab)
            .map(|t| t.display_name().to_string())
            .unwrap_or_default();
        self.did(ctx, from, tab, "closed it");
        ctx.kill_tab(tab);
        Reply::ok(format!("Closed tab {n} {name}\n"))
    }

    /// Whether Esc in a Claude pane would stop its turn, else why not: the
    /// one test `stop` refuses by and a frontend is told (`Pane.can_stop`),
    /// so the phone offers ■ exactly when the server takes it.
    pub(crate) fn stoppable(&self, ctx: &dyn Ctx, pane: PaneId) -> Result<(), String> {
        if ctx.agents().state(pane) != Some(crate::agent::State::Working) {
            return Err("its Claude isn't working".into());
        }
        // A permission auto mode asks while still working, or a dialog,
        // which Esc would refuse or close rather than stop the turn. A
        // prompt counts as a frontend is sent one, while the pane is
        // marked asked, so a numbered list in Claude's own words, with
        // nothing asked, leaves it allowed.
        let prompt_shown = self.asking(ctx, pane) && self.prompt_of(ctx, pane).is_some();
        if prompt_shown || self.dialog(ctx, pane).is_some() {
            return Err("its Claude is asking something: answer it first".into());
        }
        // Scrolled back, Esc would scroll the view down, or reach a prompt
        // hidden below it, rather than stop the turn.
        if self.scrolled_back(ctx, pane) {
            return Err(
                "its Claude's view is scrolled back: scroll it down at the computer first".into(),
            );
        }
        Ok(())
    }

    /// `stop`: Esc pressed in a pane's Claude, which stops its turn as Esc
    /// at the computer does; refused for a pane not running Claude, for one
    /// whose Claude isn't working and for one asking a permission or showing
    /// a dialog, which Esc would answer instead. With `force`, the relay's
    /// Escape, pressed whenever its Claude is working or waiting, where it
    /// answers no to what it asks. `from` names who asked, for the log.
    pub(crate) fn stop(
        &mut self,
        ctx: &mut dyn Ctx,
        pane: PaneId,
        from: Option<&str>,
        force: bool,
    ) -> Result<Reply, String> {
        self.claude_pane(ctx, pane)?;
        if !force {
            self.stoppable(ctx, pane)?;
        } else if !matches!(
            ctx.agents().state(pane),
            Some(crate::agent::State::Working | crate::agent::State::Waiting)
        ) {
            return Err("its Claude isn't in the middle of anything".into());
        }
        let tab = ctx.panes()[&pane].tab;
        ctx.press(
            pane,
            vec![screen::Press::Key(Key::new(KeyCode::Esc, Mods::NONE))],
        );
        if let Some(from) = from {
            self.did(ctx, from, tab, "Stopped");
        }
        let n = ctx.tab_number(tab);
        let name = ctx
            .tab(tab)
            .map(|t| t.display_name().to_string())
            .unwrap_or_default();
        Ok(Reply::ok(format!("Stopped tab {n} {name}\n")))
    }

    /// `clear-draft`: what is typed and unsent in a Claude pane's prompt box
    /// cleared, which the relay does before typing a message in its place.
    pub(crate) fn clear_draft(&mut self, ctx: &mut dyn Ctx, pane: PaneId) -> Result<Reply, String> {
        self.claude_pane(ctx, pane)?;
        if let Some(draft) = self.draft(ctx, pane) {
            let shown = ctx.panes()[&pane].pane.text(0);
            ctx.press(pane, screen::clearing(&shown, &draft));
        }
        Ok(Reply::ok(""))
    }

    /// `remind`: the reminder of a pane's tab set for `when` (one of the
    /// box's times, or one typed, read as the box reads it) with `note`,
    /// or, with `None`, cleared, as the workspace's box sets and clears
    /// one; refused with Settings' "Reminders" off, for a pane not running
    /// Claude, and for a time that can't be read, in the box's words.
    /// `from` names who asked, for the log.
    pub(crate) fn remind(
        &mut self,
        ctx: &mut dyn Ctx,
        pane: PaneId,
        when: Option<&str>,
        note: &str,
        from: Option<&str>,
    ) -> Result<Reply, String> {
        if !settings::is_on(settings::Key::REMINDERS) {
            return Err("reminders are off in Settings".into());
        }
        self.claude_pane(ctx, pane)?;
        let tab = ctx.panes()[&pane].tab;
        self.remind_tab(ctx, tab, when, note, from)
    }

    /// Any tab's reminder set, or cleared.
    pub(crate) fn remind_tab(
        &mut self,
        ctx: &mut dyn Ctx,
        tab: TabId,
        when: Option<&str>,
        note: &str,
        from: Option<&str>,
    ) -> Result<Reply, String> {
        let name = format!(
            "tab {} {}",
            ctx.tab_number(tab),
            ctx.tab(tab)
                .map(|t| t.display_name().to_string())
                .unwrap_or_default()
        );
        let (said, what) = match when {
            None => {
                ctx.write_reminder(tab, None);
                (
                    format!("Cleared the reminder for {name}"),
                    "Cleared its reminder".to_string(),
                )
            }
            Some(text) => {
                let text = text.trim();
                let at = remind::when(text, &util::local_now())
                    .ok_or_else(|| format!("\"{text}\" {}", remind::NOT_A_TIME))?;
                ctx.write_reminder(tab, Some((at, note.trim())));
                let at = remind::said(at);
                (
                    format!("Reminder for {name} at {at}"),
                    format!("Reminder at {at}"),
                )
            }
        };
        if let Some(from) = from {
            self.did(ctx, from, tab, &what);
        }
        Ok(Reply::ok(format!("{said}\n")))
    }

    /// `pin`: the tab of a pane running Claude pinned, or with `pin` false
    /// unpinned, as M-f does; refused for a pane not running Claude.
    /// `from` names who asked, for the log.
    pub(crate) fn pin(
        &mut self,
        ctx: &mut dyn Ctx,
        pane: PaneId,
        pin: bool,
        from: Option<&str>,
    ) -> Result<Reply, String> {
        self.claude_pane(ctx, pane)?;
        let tab = ctx.panes()[&pane].tab;
        ctx.set_pin(tab, pin);
        let (did, what) = if pin {
            ("Pinned", "Pinned it")
        } else {
            ("Unpinned", "Unpinned it")
        };
        if let Some(from) = from {
            self.did(ctx, from, tab, what);
        }
        let n = ctx.tab_number(tab);
        let name = ctx
            .tab(tab)
            .map(|t| t.display_name().to_string())
            .unwrap_or_default();
        Ok(Reply::ok(format!("{did} tab {n} {name}\n")))
    }

    /// `claude-tab`: a tab opened in the background running Claude with
    /// the prompt in the place named, for a remote front-end (`-s`), its
    /// pane marked as the tab's Claude, answered `<tab>\t<pane>\t<where>`.
    /// Where is found off this task, since it runs git: one the list of
    /// places asked from `-p`'s pane offers (`places::listed`), kept as
    /// M-t keeps a pick, or with `-l` that list itself, a place a line, or
    /// with `-a` a name or any
    /// directory, as the relay takes it (`places::resolve_place`); a
    /// worktree checked out untrusted is refused either way.
    pub(crate) fn claude_tab_asked(
        &mut self,
        ctx: &mut dyn Ctx,
        rest: &[String],
        reply: oneshot::Sender<Answer>,
    ) {
        let asked = match claude_tab_args(rest) {
            Ok(asked) => asked,
            Err(why) => {
                let _ = reply.send(Answer::Reply(Reply::fail(why)));
                return;
            }
        };
        let home = crate::paths::home();
        // The list asked from the pane given, as M-t pressed there, from
        // the same panes in the same order, the home without one.
        let here = asked
            .pane
            .trim_start_matches('%')
            .parse()
            .ok()
            .and_then(|n| ctx.pane_own_dir(PaneId(n)))
            .unwrap_or_else(|| home.clone());
        let known = Known {
            home,
            here,
            pane_dirs: crate::work::serve::pane_dirs(ctx),
        };
        let tx = ctx.queue();
        tokio::task::spawn_blocking(move || {
            if asked.list {
                let listed: String = places::place_choices(&known)
                    .iter()
                    .map(|p| format!("{p}\n"))
                    .collect();
                let _ = reply.send(Answer::Reply(Reply::ok(listed)));
                return;
            }
            let found = if asked.anywhere {
                places::resolve_place(&known, asked.place.trim())
            } else {
                places::listed(&known, asked.place.trim())
            };
            let _ = tx.send(Event::to::<Remote>(RemoteEvent::Placed {
                found,
                prompt: asked.prompt,
                from: asked.from,
                keep: asked.keep || !asked.anywhere,
                reply,
            }));
        });
    }

    fn event(&mut self, ctx: &mut dyn Ctx, event: RemoteEvent) {
        match event {
            RemoteEvent::Finished(done) => ctx.option_finished(done),
            RemoteEvent::Enter { pane, reply } => {
                // Claude may have left the pane since the text was typed.
                let answer = self.screen_refused(ctx, pane).map(|()| {
                    let enter = Key::new(KeyCode::Enter, Mods::NONE);
                    ctx.press(pane, vec![screen::Press::Key(enter)]);
                    Reply::ok("")
                });
                let _ = reply.send(Answer::Reply(answer.unwrap_or_else(Reply::fail)));
            }
            RemoteEvent::Placed {
                found,
                prompt,
                from,
                keep,
                reply,
            } => {
                let answer = found.and_then(|(dir, said)| {
                    let (tab, pane) = self.open_claude(ctx, &dir, &prompt)?;
                    // A pick from the list kept as M-t keeps one, so the
                    // two lists stay the same.
                    if keep {
                        crate::work::recent::in_background(move || {
                            crate::work::recent::pick_dir(&dir)
                        });
                    }
                    if let Ok(id) = tab.trim_start_matches('@').parse::<u32>() {
                        self.did(ctx, &from, TabId(id), &format!("opened it in {said}"));
                    }
                    Ok(Reply::ok(format!("{tab}\t{pane}\t{said}\n")))
                });
                let _ = reply.send(Answer::Reply(answer.unwrap_or_else(Reply::fail)));
            }
        }
    }

    /// A tab opened in the background in `dir`, `claude <prompt>` typed
    /// into its shell, so the shell stays once Claude exits, and its pane
    /// marked as the tab's Claude, whatever is opened beside it later.
    fn open_claude(
        &mut self,
        ctx: &mut dyn Ctx,
        dir: &Path,
        prompt: &str,
    ) -> Result<(String, String), String> {
        let ask = |server: &mut dyn Ctx, args: &[&str]| -> Result<String, String> {
            let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
            let r = server.command(&args, Path::new("/"), None, None, false);
            if r.code == 0 {
                Ok(r.stdout)
            } else {
                Err(r.stderr.trim().to_string())
            }
        };
        let dir = dir.to_string_lossy();
        let out = ask(ctx, &["new-tab", "-d", "-c", &dir])?;
        let mut ids = out.split_whitespace();
        let (Some(tab), Some(pane)) = (ids.next(), ids.next()) else {
            return Err("the tab didn't open".into());
        };
        let (tab, pane) = (tab.to_string(), pane.to_string());
        ask(
            ctx,
            &["set", "-t", &tab, super::protocol::CLAUDE_PANE, &pane],
        )?;
        // Switchboard's statusline by the flag, as every Claude started in a
        // pane gets it (`plugin::pane_settings`).
        let settings = crate::setup::plugin::statusline_wanted()
            .then(|| crate::setup::plugin::with_statusline(None))
            .flatten();
        let line = places::claude_line(prompt, settings.as_deref());
        ask(ctx, &["send-keys", "-l", "-t", &pane, "--", &line])?;
        ask(ctx, &["send-keys", "-t", &pane, "Enter"])?;
        Ok((tab, pane))
    }

    /// Something done from elsewhere (`from`, the phone), written in the
    /// server's log alone: no notification, since the tab shows what was
    /// done there.
    pub(crate) fn did(&self, ctx: &dyn Ctx, from: &str, tab: TabId, what: &str) {
        let n = ctx.tab_number(tab);
        let name = ctx
            .tab(tab)
            .map(|t| t.display_name().to_string())
            .unwrap_or_default();
        eprintln!("switchboard server: from your {from}: tab {n} ({name}): {what}");
    }
}

/// Where else the phone answers what it can't: the tab's screen, asked by
/// the phone while Settings' `phone_screen` is on, never another
/// front-end (the macOS app's notifications), which has no such view.
fn on_its_screen(from: Option<&str>) -> &'static str {
    if from == Some("phone") && settings::is_on(settings::Key::PHONE_SCREEN) {
        " or on the tab's screen"
    } else {
        ""
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_message_is_cut_to_a_line() {
        assert_eq!(short("one\ntwo  three"), "one two three");
        let long = "x".repeat(200);
        let cut = short(&long);
        assert_eq!(cut.chars().count(), SAID_WIDTH);
        assert!(cut.ends_with('…'));
    }

    #[test]
    fn a_prompt_reads_as_its_options() {
        let found =
            screen::options_in("Do you want to proceed?\n❯ 1. Yes\n  2. No\n\nEsc to cancel\n")
                .unwrap();
        let v = prompt_json(&found);
        assert_eq!(v["question"], "Do you want to proceed?");
        assert_eq!(v["options"][1]["label"], "No");
        assert_eq!(v["multi"], false);
        assert_eq!(v["options"][1]["detail"], "", "no explainer under it");
        let explained = screen::options_in(
            "Which way?\n❯ 1. Fast\n     Skips the checks\n  2. Slow\n     Runs every check\n\nEnter to select\n",
        )
        .unwrap();
        let v = prompt_json(&explained);
        assert_eq!(v["options"][0]["detail"], "Skips the checks");
        assert_eq!(v["options"][1]["detail"], "Runs every check");
    }

    #[test]
    fn a_prompt_of_several_questions_carries_its_steps_and_the_step_shown() {
        let screen = "\
 ← ☒ Colors  ☐ Size  ✔ Submit  →

Which size should it open at?

❯ 1. Compact
  2. Roomy
  3. Type something
──────────────────
  4. Chat about this

 Enter to select · ↑/↓ to navigate · Esc to cancel";
        let mut found = screen::options_in(screen).unwrap();
        let plain = prompt_json(&found);
        assert_eq!(
            plain["steps"][0],
            json!({"name": "Colors", "answered": true, "submit": false})
        );
        assert_eq!(plain["steps"][2]["submit"], true);
        assert_eq!(plain["shown"], Value::Null);
        assert_eq!(plain["cursor"], 1);
        assert_eq!(plain["review"], json!([]));
        let lit = ratatui::style::Style::new().bg(ratatui::style::Color::Indexed(4));
        let row = vec![
            ratatui::text::Span::raw(" ←  ☒ Colors "),
            ratatui::text::Span::styled(" ☐ Size ", lit),
            ratatui::text::Span::raw(" ✔ Submit  →"),
        ];
        screen::read_shown(&mut found, &[row]);
        let v = prompt_json(&found);
        assert_eq!(v["shown"], 1);
        assert_ne!(v["id"], plain["id"], "the step shown is part of its id");
    }

    #[test]
    fn submits_step_carries_each_answer_and_none_for_one_unanswered() {
        let screen = "\
  Ask  Colors ✔   Size   Submit

  Colors:  Blue
  Size:    Not answered

  ❯ 1. Submit answers
    2. Cancel

  ↑/↓ to navigate · ←/→ to switch · enter to select · esc to cancel";
        let v = prompt_json(&screen::options_in(screen).unwrap());
        assert_eq!(v["shown"], 2, "Submit's step");
        assert_eq!(
            v["review"],
            json!([
                {"question": "Colors", "answer": "Blue", "step": 0},
                {"question": "Size", "answer": null, "step": 1},
            ])
        );
    }
}

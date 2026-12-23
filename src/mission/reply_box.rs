//! The Slack view's reply box (UX 2.0 board 108), opened from a message's
//! menu with Settings' `slack_reply` on: where the reply goes in its title
//! and first line, the message it answers quoted, a box to type in, and
//! Send and Cancel as buttons, drawn by `mission::text_box`. What is typed is a multi-line `ui::field`,
//! as every box's typing is (the cursor keys, wrapping, undo): Enter on the
//! text is Send, and S-Enter and M-Enter a new line; Send is a Tab stop
//! too, pressed with Enter or Space, or a click; Esc cancels. Nothing is
//! sent from here alone:
//! Send closes it with what was typed (`Outcome::Picked`, its query the
//! text, as typed), and the server makes a draft of it in Slack (board
//! 109) or, with your own Slack sign-in stored or Settings' `slack_send_as`
//! at once, asks before sending,
//! coming back here with the text kept on a no, and on a draft or a send
//! that failed, saying why in the box for a send. Its last row says which
//! of the two Send does.
//!
//! Mentions (board 225): `@` typed at the start of the text or after a
//! blank opens a list of the workspace's people under it, which the
//! server reads with your own Slack sign-in (`slack_api::people`) as the
//! box opens and hands it (`set_people`), filtered as you type by display
//! name, real name and handle (`ui::menu::Filter`), best first, eight at
//! most; the word being completed is underlined, its @ in the accent.
//! `kit::nav::typing_rows` moves through it; Enter, Tab or a click inserts
//! the person as `@<display name>`, kept beside the text as a `Mention`
//! and drawn in the accent, which a Backspace into it takes out whole;
//! Esc, a blank once the words begin no one's name, or the cursor leaving the word
//! closes it, leaving what was typed. Send gives the mentions still in the
//! text in its outcome's value (`mentions_of`), so the reply leaves with
//! Slack's mention of each, however it leaves. Without a sign-in of your
//! own, `@` types as ever and a row above the buttons says mentions need one, or,
//! when the people couldn't be read, why. New,
//! with no tmux-version file behind it.

use ratatui::buffer::Buffer;
use ratatui::style::Modifier;
use ratatui::text::Span;

use super::text_box::TextBox;
use crate::day::slack_api::Person;
use crate::day::slack_reply::{Mention, Reply, mention_spans};
use crate::mux::input::{Key, KeyCode, Mods, Mouse};
use crate::ui::draw::{self, BoxLine, BoxSpec, Drawn, Gesture, Hit};
use crate::ui::field::Field;
use crate::ui::kit::{self, AvatarSize, Tone};
use crate::ui::menu::Filter;
use crate::ui::{Look, Outcome, Overlay, Step};

/// The box's inside, while the screen leaves room around it.
const WIDTH: usize = 80;
/// The lines of the message it answers shown at most.
const QUOTE_ROWS: usize = 2;

/// The keys on the box's last row.
const KEYS: &str = "↵ send  S-↵ new line  esc cancel";
/// The keys on its last row while the list of people is open.
const LIST_KEYS: &str = "↑↓ move  ↵ tab insert  esc close";
/// The people the list shows at most.
const LIST_ROWS: usize = 8;
/// The list's inside.
const LIST_WIDTH: usize = 38;
/// What the last row says once `@` is typed without a sign-in of your own.
pub const MENTIONS_NEED: &str =
    "Mentions need your own Slack sign-in (switchboard setup slack-user)";

/// The list of people while it is open: where its @ is, and which of the
/// people match what is typed after it, best first, the chosen one among
/// them.
struct Listing {
    at: usize,
    /// The bytes after the cursor as the @ was typed: written before it,
    /// so a pick leaves them.
    after: usize,
    shown: Vec<usize>,
    chosen: usize,
}

/// The mentions still in a Send's text, from its outcome's value.
pub fn mentions_of(value: &str) -> Vec<Mention> {
    serde_json::from_str(value).unwrap_or_default()
}

pub struct ReplyBox {
    /// This box, among every reply box opened, so a read of the people
    /// answers only the box that started it.
    pub id: u64,
    reply: Reply,
    title: String,
    text: TextBox,
    /// The rows the text may grow to, from the screen's height.
    most: usize,
    /// Why the last Send didn't send, when it didn't.
    failed: Option<String>,
    /// Send makes a draft in Slack, rather than sending.
    draft: bool,
    drawn: Option<Drawn>,
    /// Where it opens: the middle, or beside the click that opened it.
    place: draw::Place,
    /// The workspace's people, once read (`read`).
    people: Vec<Person>,
    read: bool,
    /// Why mentions can't be offered, when they can't (no sign-in of your
    /// own, or Slack refusing it), and whether `@` was typed since, so the
    /// last row says it.
    no_mentions: Option<String>,
    said_no_mentions: bool,
    /// The people picked, as the text names them.
    mentions: Vec<Mention>,
    list: Option<Listing>,
    list_drawn: Option<Drawn>,
}

impl ReplyBox {
    /// The box for `reply`, with `text` typed to start with (what a no to
    /// Send's question brings back).
    pub fn new(reply: Reply, text: &str) -> ReplyBox {
        static OPENED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        ReplyBox {
            id: OPENED.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
            title: reply.title(),
            reply,
            text: TextBox::new(
                Field::new().multi_line().keep_tabs().with_text(text),
                "Your reply",
                "Send",
            ),
            most: super::text_box::LEAST_ROWS,
            failed: None,
            draft: false,
            drawn: None,
            place: draw::Place::Center,
            people: Vec::new(),
            read: false,
            no_mentions: None,
            said_no_mentions: false,
            mentions: Vec::new(),
            list: None,
            list_drawn: None,
        }
    }

    /// The box with `mentions` picked before (what a no to Send's question
    /// brings back).
    pub fn with_mentions(mut self, mentions: Vec<Mention>) -> ReplyBox {
        self.mentions = mentions;
        self
    }

    /// The workspace's people, read once it opened.
    pub fn set_people(&mut self, mut people: Vec<Person>) {
        people.sort_by_key(|p| p.name.to_lowercase());
        self.people = people;
        self.read = true;
        self.no_mentions = None;
        self.track();
    }

    /// Mentions can't be offered, saying why once `@` is typed; a list
    /// open closes.
    pub fn mentions_off(&mut self, why: String) {
        self.no_mentions = Some(why);
        if self.list.take().is_some() {
            self.said_no_mentions = true;
        }
    }

    /// The people matching `typed`, best first, `LIST_ROWS` at most.
    fn matching(&self, typed: &str) -> Vec<usize> {
        let labels: Vec<String> = self
            .people
            .iter()
            .map(|p| format!("{} {} {}", p.name, p.real, p.handle))
            .collect();
        let mut shown = Filter::of(typed, true).shown(&labels);
        shown.truncate(LIST_ROWS);
        shown
    }

    /// The list kept to what is typed after its @ up to the cursor: closed
    /// once the cursor goes back past the @, the @ is gone, a new line is
    /// typed, or a blank before anyone matches; else filtered again, its first match chosen
    /// when what matches changed.
    fn track(&mut self) {
        // A mention taken out of the text is forgotten, so its name typed
        // again by hand is text.
        let kept = self.mentions_in_text();
        self.mentions.retain(|m| kept.contains(m));
        let Some(list) = &self.list else {
            return;
        };
        let text = self.text.field.text();
        let cursor = self.text.field.cursor();
        let at = list.at;
        let typed = text
            .get(at + 1..cursor)
            .filter(|_| text[at..].starts_with('@'));
        // The cursor moved on into what was written after the @ before
        // it was typed: out of the word.
        let past = cursor > text.len().saturating_sub(list.after);
        let Some(typed) = typed.filter(|t| !t.contains('\n') && !past) else {
            self.list = None;
            return;
        };
        // Slack's own @here, @channel and @everyone are no one's name.
        let everyone = ["here", "channel", "everyone"]
            .iter()
            .any(|w| typed.eq_ignore_ascii_case(w));
        let lower = typed.to_lowercase();
        let someones = self.people.iter().any(|p| {
            [&p.name, &p.real, &p.handle]
                .iter()
                .any(|n| n.to_lowercase().starts_with(&lower))
        });
        if everyone && !someones {
            self.list = None;
            return;
        }
        let mut shown = self.matching(typed);
        // Past a blank, only a name the words begin (a display or real
        // name of more than one word) keeps it open: other words are the
        // reply's own.
        if typed.contains(char::is_whitespace) {
            let words = typed.to_lowercase();
            let begins = |n: &str| n.to_lowercase().starts_with(&words);
            shown.retain(|&i| begins(&self.people[i].name) || begins(&self.people[i].real));
        }
        let blank_before_any = typed.starts_with(char::is_whitespace)
            || (typed.contains(char::is_whitespace) && shown.is_empty());
        if blank_before_any {
            self.list = None;
            return;
        }
        let list = self.list.as_mut().expect("open");
        if list.shown != shown {
            list.chosen = 0;
        }
        list.shown = shown;
    }

    /// After a key that typed `@`: the list opens when it starts a word,
    /// or, without people to offer, the last row says why.
    fn typed_at(&mut self) {
        let text = self.text.field.text();
        let cursor = self.text.field.cursor();
        let Some(at) = cursor
            .checked_sub(1)
            .filter(|_| text[..cursor].ends_with('@'))
        else {
            return;
        };
        if !text[..at]
            .chars()
            .next_back()
            .is_none_or(char::is_whitespace)
        {
            return;
        }
        if self.no_mentions.is_some() {
            self.said_no_mentions = true;
            return;
        }
        let after = text.len() - cursor;
        self.list = Some(Listing {
            at,
            after,
            shown: Vec::new(),
            chosen: 0,
        });
        self.track();
    }

    /// The chosen person put in place of the @ and what follows it, as
    /// `@<name>` and a space, the list closed.
    fn pick(&mut self, row: usize) {
        let Some(person) = self
            .list
            .as_ref()
            .and_then(|list| list.shown.get(row))
            .and_then(|&i| self.people.get(i))
            .cloned()
        else {
            return;
        };
        let Some(list) = self.list.take() else {
            return;
        };
        let text = self.text.field.text();
        let cursor = self.text.field.cursor();
        // The rest of the word the cursor is in goes too, while what was
        // typed is that one word; past a blank, what follows the cursor
        // was written before and stays.
        let written = text.len().saturating_sub(list.after).max(cursor);
        let word_end = if text[list.at..cursor].contains(char::is_whitespace) {
            cursor
        } else {
            text[cursor..]
                .find(char::is_whitespace)
                .map_or(text.len(), |i| cursor + i)
                .min(written)
        };
        let word_end = (word_end..=text.len())
            .find(|&i| text.is_char_boundary(i))
            .unwrap_or(text.len());
        let rest = &text[word_end..];
        let gap = if rest.starts_with(char::is_whitespace) {
            ""
        } else {
            " "
        };
        let inserted = format!("@{}{gap}", person.name);
        let new = format!("{}{inserted}{rest}", &text[..list.at]);
        self.text.field.set(&new);
        self.text.field.set_cursor(list.at + inserted.len());
        let mention = Mention {
            name: person.name,
            id: person.id,
        };
        self.mentions.retain(|m| m.name != mention.name);
        self.mentions.push(mention);
    }

    /// Backspace at the end of a mention: all of it taken out.
    fn backspace_mention(&mut self) -> bool {
        let text = self.text.field.text();
        let cursor = self.text.field.cursor();
        let Some((range, _)) = mention_spans(text, &self.mentions)
            .into_iter()
            .find(|(r, _)| r.start < cursor && cursor <= r.end)
        else {
            return false;
        };
        let new = format!("{}{}", &text[..range.start], &text[range.end..]);
        self.text.field.set(&new);
        self.text.field.set_cursor(range.start);
        true
    }

    /// The mentions still in the text.
    fn mentions_in_text(&self) -> Vec<Mention> {
        let text = self.text.field.text();
        let mut kept: Vec<Mention> = Vec::new();
        for (_, i) in mention_spans(text, &self.mentions) {
            if !kept.contains(&self.mentions[i]) {
                kept.push(self.mentions[i].clone());
            }
        }
        kept
    }

    /// The parts of the text drawn in a look of their own: each mention in
    /// the accent, bold; the word the list completes underlined, its @ in
    /// the accent.
    fn marks(&self, look: &Look) -> Vec<(std::ops::Range<usize>, ratatui::style::Style)> {
        let theme = &look.theme;
        let accent = Tone::Accent.style(theme);
        let mut marks: Vec<_> = mention_spans(self.text.field.text(), &self.mentions)
            .into_iter()
            .map(|(r, _)| (r, accent.add_modifier(Modifier::BOLD)))
            .collect();
        if let Some(list) = &self.list {
            let cursor = self.text.field.cursor();
            let underline = ratatui::style::Style::new().add_modifier(Modifier::UNDERLINED);
            marks.push((list.at..cursor, underline));
            marks.push((list.at..list.at + 1, accent));
        }
        marks
    }

    /// The list's lines: a person a row, the kit's Small avatar, their
    /// display name, then their real name and handle dim; the chosen row
    /// in the kit's chosen look. While the people are still being read,
    /// or nobody matches, a dim line says so.
    fn list_lines(&self, list: &Listing, look: &Look) -> Vec<BoxLine> {
        let theme = &look.theme;
        if list.shown.is_empty() {
            let said = if !self.read {
                " Reading your Slack's people…"
            } else {
                " Nobody matches"
            };
            return vec![BoxLine::text(said, Tone::Dim.style(theme))];
        }
        list.shown
            .iter()
            .enumerate()
            .map(|(row, &i)| {
                let p = &self.people[i];
                let chosen = row == list.chosen;
                let mut spans = vec![Span::raw(" ")];
                spans.extend(kit::avatar(&p.name, AvatarSize::Small).remove(0));
                spans.push(Span::raw(" "));
                let name = if chosen {
                    Tone::Text.bold(theme)
                } else {
                    Tone::Text.style(theme)
                };
                spans.push(Span::styled(p.name.clone(), name));
                let about: Vec<&str> = [p.real.as_str(), p.handle.as_str()]
                    .into_iter()
                    .filter(|s| !s.is_empty() && *s != p.name)
                    .collect();
                if !about.is_empty() {
                    spans.push(Span::styled(
                        format!("  {}", about.join(" · ")),
                        Tone::Dim.style(theme),
                    ));
                }
                BoxLine::spans(kit::row(spans, LIST_WIDTH, chosen, theme)).clickable()
            })
            .collect()
    }

    /// A key while the list is open and the text has the keys: moving
    /// through it, picking or closing it; `None` for a key that types.
    fn list_key(&mut self, key: Key) -> Option<Step> {
        let list = self.list.as_mut()?;
        let k = key.normalized();
        if let Some(rows) = kit::nav::typing_rows(k) {
            // With no one listed, the key moves the cursor as ever.
            if list.shown.is_empty() {
                self.list = None;
                return None;
            }
            let last = list.shown.len().saturating_sub(1) as isize;
            list.chosen = (list.chosen as isize + rows).clamp(0, last) as usize;
            return Some(Step::Redraw);
        }
        match k.code {
            KeyCode::Esc => {
                self.list = None;
                Some(Step::Redraw)
            }
            KeyCode::Enter | KeyCode::Tab if k.mods == Mods::NONE => {
                // While the people are still being read, nothing is sent
                // or left: Esc closes the list for that.
                if !self.read {
                    return Some(Step::Same);
                }
                // With nobody to pick, the key does what it does without
                // the list: Enter sends, Tab moves on.
                if list.shown.is_empty() {
                    self.list = None;
                    return None;
                }
                let chosen = list.chosen;
                self.pick(chosen);
                Some(Step::Redraw)
            }
            _ => None,
        }
    }

    /// A Send's outcome with the mentions still in its text as its value.
    fn with_sent_mentions(&self, step: Step) -> Step {
        match step {
            Step::Close(Outcome::Picked(mut p)) => {
                p.value = serde_json::to_string(&self.mentions_in_text()).unwrap_or_default();
                Step::Close(Outcome::Picked(p))
            }
            other => other,
        }
    }

    /// The box again after a Send that failed, saying why.
    pub fn failed(mut self, why: Option<String>) -> ReplyBox {
        self.failed = why;
        self
    }

    /// The box whose Send makes a draft in Slack (`draft`), or sends.
    pub fn as_draft(mut self, draft: bool) -> ReplyBox {
        self.draft = draft;
        self
    }

    fn lines(&mut self, inner: usize, look: &Look) -> Vec<BoxLine> {
        let theme = &look.theme;
        let mut lines: Vec<BoxLine> = Vec::new();
        // Where it goes, the conversation bold.
        let to = self.reply.to_line();
        let place = &self.reply.place;
        let mut head = vec![Span::raw(" ")];
        match to.split_once(place.as_str()) {
            Some((before, after)) => {
                head.push(Span::styled(before.to_string(), Tone::Dim.style(theme)));
                head.push(Span::styled(place.clone(), Tone::Text.bold(theme)));
                head.push(Span::styled(after.to_string(), Tone::Dim.style(theme)));
            }
            None => head.push(Span::styled(to, Tone::Dim.style(theme))),
        }
        lines.push(BoxLine::spans(kit::fit(head, inner, Default::default())));
        lines.push(BoxLine::blank());
        // The message it answers, quoted under a faint bar.
        let who = &self.reply.author;
        let room = inner.saturating_sub(4);
        let said = self
            .reply
            .text
            .split_whitespace()
            .collect::<Vec<_>>()
            .join(" ");
        let quoted = draw::wrap(&format!("{who}  {said}"), room);
        let shown = quoted.len().min(QUOTE_ROWS);
        for (i, line) in quoted.iter().take(shown).enumerate() {
            let mut line = line.clone();
            if i + 1 == shown && quoted.len() > shown {
                line = draw::cut(&format!("{line} …"), room);
            }
            let mut spans = vec![Span::styled(" ▎ ", Tone::Faint.style(theme))];
            match line.strip_prefix(who.as_str()).filter(|_| i == 0) {
                Some(rest) => {
                    spans.push(Span::styled(who.clone(), Tone::Text.bold(theme)));
                    spans.push(Span::styled(rest.to_string(), Tone::Dim.style(theme)));
                }
                None => spans.push(Span::styled(line, Tone::Dim.style(theme))),
            }
            lines.push(BoxLine::spans(spans));
        }
        lines.push(BoxLine::blank());
        // What you type, on the panel, its last rows shown with the cursor.
        self.text.marks = self.marks(look);
        self.text.text_lines(&mut lines, inner, self.most, look);
        if let Some(why) = &self.failed {
            for line in draw::wrap(why, inner.saturating_sub(2)) {
                lines.push(BoxLine::text(format!(" {line}"), Tone::Failed.style(theme)));
            }
        }
        // Why @ offers no one, once it was typed.
        if let Some(why) = self.no_mentions.as_ref().filter(|_| self.said_no_mentions) {
            let why = draw::cut(why, inner.saturating_sub(2));
            lines.push(BoxLine::text(format!(" {why}"), Tone::Dim.style(theme)));
        }
        // As whom, then Cancel and Send at the right.
        let note = if self.draft {
            " as a draft in Slack, for you to send there"
        } else {
            " as you, from your Slack sign-in"
        };
        self.text.buttons_line(&mut lines, inner, note, look);
        lines
    }
}

impl Overlay for ReplyBox {
    fn unsaved(&self) -> bool {
        !self.text.field.text().trim().is_empty()
    }

    fn drawn(&self) -> Option<&Drawn> {
        self.drawn.as_ref()
    }

    fn kind(&self) -> &'static str {
        "slack-reply"
    }

    fn stands_out(&self) -> Option<ratatui::layout::Rect> {
        self.drawn.as_ref().map(|d| d.outer)
    }

    fn draw(&mut self, buf: &mut Buffer, look: &Look) {
        let inner = (buf.area.width as usize).saturating_sub(6).min(WIDTH);
        // Its own lines around the text: the head and the quote, the blank
        // lines, the buttons, and the box's border, title and keys.
        let said = self.no_mentions.is_some() && self.said_no_mentions;
        let around = 4 + QUOTE_ROWS + 6 + usize::from(self.failed.is_some()) + usize::from(said);
        self.most = TextBox::most_rows(buf.area.height as usize, around);
        let lines = self.lines(inner, look);
        let mut spec = BoxSpec::new(&self.title, &lines);
        spec.keys = Some(if self.list.is_some() { LIST_KEYS } else { KEYS });
        spec.width = inner as u16;
        spec.place = self.place;
        spec.close_lit = self.text.close_lit();
        let drawn = draw::draw_box(buf, &spec, look);
        // The list, under the word it completes, its left edge at the @.
        self.list_drawn = self.list.as_ref().and_then(|list| {
            let (x, y) = self.text.screen_of(list.at, &drawn)?;
            let lines = self.list_lines(list, look);
            let mut spec = BoxSpec::new("", &lines);
            spec.width = LIST_WIDTH as u16;
            spec.closes = false;
            spec.place = draw::Place::At {
                x: x.saturating_sub(1),
                y: y + 1,
            };
            Some(draw::draw_box(buf, &spec, look))
        });
        self.drawn = Some(drawn);
    }

    fn open_near(&mut self, (x, y): (u16, u16)) {
        self.place = draw::Place::Near { x, y };
    }

    fn key(&mut self, key: Key, look: &Look) -> Step {
        if self.text.typing() {
            if let Some(step) = self.list_key(key) {
                return step;
            }
            let k = key.normalized();
            if k.code == KeyCode::Backspace && k.mods == Mods::NONE && self.backspace_mention() {
                self.track();
                return Step::Redraw;
            }
        }
        let step = self.text.key(key, look);
        // Tab's focus leaving the text (S-Tab to Cancel) closes the list.
        if !self.text.typing() {
            self.list = None;
        }
        self.track();
        if key.normalized().code == KeyCode::Char('@') && self.list.is_none() {
            self.typed_at();
        }
        self.with_sent_mentions(step)
    }

    fn mouse(&mut self, mouse: Mouse, look: &Look) -> Step {
        if let Some(list) = &self.list_drawn
            && let Hit::Line(row, _) = list.hit(mouse.col, mouse.row)
        {
            return match draw::gesture(&mouse) {
                Gesture::Click => {
                    self.pick(row);
                    Step::Redraw
                }
                Gesture::Move => match self.list.as_mut() {
                    Some(list) if list.chosen != row && row < list.shown.len() => {
                        list.chosen = row;
                        Step::Redraw
                    }
                    _ => Step::Same,
                },
                _ => Step::Same,
            };
        }
        let step = self.text.mouse(mouse, self.drawn.as_ref(), look);
        self.track();
        self.with_sent_mentions(step)
    }

    fn paste(&mut self, text: &str, _look: &Look) -> Step {
        let step = self.text.paste(text);
        self.track();
        step
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mux::input::{KeyCode, Mods};
    use crate::ui::Outcome;

    fn reply() -> Reply {
        Reply {
            channel: "C1".into(),
            thread: Some("1700000000.000100".into()),
            place: "#web-app".into(),
            dm: false,
            starter: "Ana".into(),
            author: "Ana".into(),
            text: "can you look at the RSVP menu?".into(),
            replies: Some(3),
            shown: None,
            link: None,
        }
    }

    fn text_of(b: &mut ReplyBox) -> String {
        let lines = b.lines(WIDTH, &Look::default());
        lines
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    #[test]
    fn it_names_where_it_goes_and_quotes_the_message() {
        let mut b = ReplyBox::new(reply(), "");
        assert_eq!(b.title, "Reply in Ana's thread · #web-app");
        let text = text_of(&mut b);
        assert!(
            text.contains("To #web-app, in the thread Ana started · 3 replies"),
            "{text}"
        );
        assert!(
            text.contains("Ana  can you look at the RSVP menu?"),
            "{text}"
        );
        assert!(text.contains("Your reply"), "{text}");
        assert!(text.contains("Send"), "{text}");
        assert!(text.contains("Cancel"), "{text}");
    }

    #[test]
    fn it_quotes_the_threads_latest_reply_and_names_who_started_it() {
        let latest = Reply {
            author: "Ben".into(),
            text: "fixed on main".into(),
            ..reply()
        };
        let mut b = ReplyBox::new(latest, "");
        assert_eq!(b.title, "Reply in Ana's thread · #web-app");
        let text = text_of(&mut b);
        assert!(
            text.contains("To #web-app, in the thread Ana started · 3 replies"),
            "{text}"
        );
        assert!(text.contains("Ben  fixed on main"), "{text}");
        assert!(!text.contains("RSVP"), "{text}");
    }

    #[test]
    fn its_last_row_says_whether_send_makes_a_draft() {
        let text = text_of(&mut ReplyBox::new(reply(), "").as_draft(true));
        assert!(
            text.contains("as a draft in Slack, for you to send there"),
            "{text}"
        );
        let text = text_of(&mut ReplyBox::new(reply(), ""));
        assert!(text.contains("as you, from your Slack sign-in"), "{text}");
    }

    #[test]
    fn a_send_that_failed_comes_back_with_the_text_and_why() {
        let mut b = ReplyBox::new(reply(), "On it")
            .failed(Some("Couldn't send it: Slack isn't connected".into()));
        let text = text_of(&mut b);
        assert!(text.contains("On it"), "{text}");
        assert!(
            text.contains("Couldn't send it: Slack isn't connected"),
            "{text}"
        );
    }

    #[test]
    fn enter_on_the_text_sends_it_as_typed_and_nothing_when_empty() {
        let look = Look::default();
        let mut b = ReplyBox::new(reply(), "");
        // Nothing typed, or only blanks: the box stays, with nothing added.
        assert_eq!(b.key(Key::plain(KeyCode::Enter), &look), Step::Redraw);
        typed(&mut b, &chars("  "));
        assert_eq!(b.key(Key::plain(KeyCode::Enter), &look), Step::Redraw);
        assert_eq!(b.text.field.text(), "  ");
        let mut b = ReplyBox::new(reply(), "");
        typed(&mut b, &chars("On it"));
        typed(&mut b, &[Key::new(KeyCode::Enter, Mods::SHIFT)]);
        typed(&mut b, &chars("before 3:00 "));
        match b.key(Key::plain(KeyCode::Enter), &look) {
            Step::Close(Outcome::Picked(p)) => assert_eq!(p.query, "On it\nbefore 3:00 "),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn the_keys_line_says_enter_sends_and_s_enter_is_a_new_line() {
        assert_eq!(KEYS, "↵ send  S-↵ new line  esc cancel");
    }

    #[test]
    fn tab_reaches_send_and_cancel_and_esc_cancels() {
        let look = Look::default();
        let mut b = ReplyBox::new(reply(), "");
        // Send with nothing typed stays.
        b.key(Key::plain(KeyCode::Tab), &look);
        assert_eq!(b.key(Key::plain(KeyCode::Enter), &look), Step::Redraw);
        typed(&mut b, &chars("On it"));
        b.key(Key::plain(KeyCode::Tab), &look);
        match b.key(Key::plain(KeyCode::Enter), &look) {
            Step::Close(Outcome::Picked(p)) => assert_eq!(p.query, "On it"),
            other => panic!("{other:?}"),
        }
        let mut b = ReplyBox::new(reply(), "kept");
        b.key(Key::plain(KeyCode::Tab), &look);
        b.key(Key::plain(KeyCode::Tab), &look);
        assert_eq!(
            b.key(Key::plain(KeyCode::Enter), &look),
            Step::Close(Outcome::Dismissed)
        );
        assert_eq!(
            ReplyBox::new(reply(), "x").key(Key::plain(KeyCode::Esc), &look),
            Step::Close(Outcome::Dismissed)
        );
    }

    fn typed(b: &mut ReplyBox, keys: &[Key]) {
        let look = Look::default();
        for k in keys {
            b.key(*k, &look);
        }
    }

    fn chars(text: &str) -> Vec<Key> {
        text.chars().map(|c| Key::plain(KeyCode::Char(c))).collect()
    }

    fn query(b: &mut ReplyBox) -> String {
        let look = Look::default();
        b.key(Key::plain(KeyCode::Tab), &look);
        match b.key(Key::plain(KeyCode::Enter), &look) {
            Step::Close(Outcome::Picked(p)) => p.query,
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn s_enter_and_m_enter_are_new_lines_and_the_keys_after_them_land() {
        for new_line in [
            Key::new(KeyCode::Enter, Mods::SHIFT),
            // S-Enter from a terminal without kitty's keyboard protocol.
            Key::new(KeyCode::Char('\r'), Mods::ALT),
            Key::new(KeyCode::Enter, Mods::ALT),
        ] {
            let mut b = ReplyBox::new(reply(), "");
            typed(&mut b, &chars("On it"));
            typed(&mut b, &[new_line]);
            typed(&mut b, &chars("- the menu"));
            typed(&mut b, &[new_line]);
            typed(&mut b, &chars("- the refresh"));
            let text = text_of(&mut b);
            assert!(text.contains("- the menu"), "{text}");
            assert!(text.contains("- the refresh"), "{text}");
            assert_eq!(query(&mut b), "On it\n- the menu\n- the refresh");
        }
    }

    #[test]
    fn the_cursor_moves_and_undo_takes_back_a_word_as_in_every_box() {
        let mut b = ReplyBox::new(reply(), "");
        typed(&mut b, &chars("On it today"));
        typed(&mut b, &[Key::new(KeyCode::Left, Mods::ALT)]);
        typed(&mut b, &chars("later "));
        assert_eq!(b.text.field.text(), "On it later today");
        typed(&mut b, &[Key::new(KeyCode::Char('z'), Mods::CTRL)]);
        assert_eq!(b.text.field.text(), "On it today");
        typed(&mut b, &[Key::plain(KeyCode::Home)]);
        typed(&mut b, &chars("Yes, "));
        assert_eq!(query(&mut b), "Yes, On it today");
    }

    #[test]
    fn a_paste_keeps_its_lines_and_tabs_as_sent() {
        let look = Look::default();
        let mut b = ReplyBox::new(reply(), "");
        b.paste("a\tb\r\nc\x1b", &look);
        assert_eq!(query(&mut b), "a\tb\nc");
    }

    #[test]
    fn a_long_reply_wraps_and_keeps_the_cursor_in_sight() {
        let mut b = ReplyBox::new(reply(), "");
        let words = "word ".repeat(100);
        typed(&mut b, &chars(words.trim_end()));
        typed(&mut b, &chars(" END"));
        let text = text_of(&mut b);
        assert!(
            text.contains("END▏"),
            "the last row shown, with the cursor: {text}"
        );
        let rows = text.lines().filter(|l| l.contains("word")).count();
        assert_eq!(rows, super::super::text_box::LEAST_ROWS, "{text}");
        assert!(
            text.lines().all(|l| draw::width(l) <= WIDTH),
            "nothing past the box: {text}"
        );
    }
    fn people() -> Vec<Person> {
        let person = |id: &str, name: &str, real: &str, handle: &str| Person {
            id: id.into(),
            name: name.into(),
            real: real.into(),
            handle: handle.into(),
        };
        vec![
            person("U2", "Adam", "Adam Reyes", "areyes"),
            person("U1", "Ada", "Ada Lovelace", "ada"),
            person("U3", "Ben", "Ben Okafor", "ben"),
            person("U4", "Lin", "Lin Hadley", "lin"),
        ]
    }

    /// A box with the people read.
    fn with_people() -> ReplyBox {
        let mut b = ReplyBox::new(reply(), "");
        b.set_people(people());
        b
    }

    fn shown(b: &ReplyBox) -> Vec<String> {
        b.list
            .as_ref()
            .map(|l| l.shown.iter().map(|&i| b.people[i].name.clone()).collect())
            .unwrap_or_default()
    }

    fn sent(b: &mut ReplyBox) -> (String, Vec<Mention>) {
        let look = Look::default();
        match b.key(Key::plain(KeyCode::Enter), &look) {
            Step::Close(Outcome::Picked(p)) => (p.query, mentions_of(&p.value)),
            other => panic!("{other:?}"),
        }
    }

    fn ada() -> Mention {
        Mention {
            name: "Ada".into(),
            id: "U1".into(),
        }
    }

    #[test]
    fn at_lists_the_people_best_first_and_enter_inserts_the_chosen_one() {
        let mut b = with_people();
        typed(&mut b, &chars("Thanks @"));
        assert_eq!(
            shown(&b),
            ["Ada", "Adam", "Ben", "Lin"],
            "everyone, by name"
        );
        typed(&mut b, &chars("ad"));
        assert_eq!(shown(&b)[0], "Ada");
        // Enter picks rather than sends.
        assert_eq!(
            b.key(Key::plain(KeyCode::Enter), &Look::default()),
            Step::Redraw
        );
        assert!(b.list.is_none());
        assert_eq!(b.text.field.text(), "Thanks @Ada ");
        typed(&mut b, &chars("for this"));
        assert_eq!(sent(&mut b), ("Thanks @Ada for this".into(), vec![ada()]));
    }

    #[test]
    fn the_list_filters_by_real_name_and_handle_and_moves_with_the_arrows_and_tab_picks() {
        let mut b = with_people();
        typed(&mut b, &chars("@okafor"));
        assert_eq!(shown(&b), ["Ben"]);
        let mut b = with_people();
        typed(&mut b, &chars("@a"));
        assert_eq!(shown(&b)[..2], ["Ada", "Adam"]);
        typed(&mut b, &[Key::plain(KeyCode::Down)]);
        typed(&mut b, &[Key::new(KeyCode::Char('p'), Mods::CTRL)]);
        typed(&mut b, &[Key::new(KeyCode::Char('n'), Mods::CTRL)]);
        typed(&mut b, &[Key::plain(KeyCode::Tab)]);
        assert_eq!(b.text.field.text(), "@Adam ");
        assert!(b.text.typing(), "Tab picked rather than moved to Send");
    }

    #[test]
    fn picking_inside_the_word_takes_the_whole_word_and_enter_on_no_match_sends() {
        let mut b = with_people();
        typed(&mut b, &chars("hi @adx"));
        typed(&mut b, &[Key::plain(KeyCode::Left)]);
        typed(&mut b, &[Key::plain(KeyCode::Enter)]);
        assert_eq!(b.text.field.text(), "hi @Ada ");
        // After a blank, the word already there stays.
        let mut b = with_people();
        typed(&mut b, &chars("please review"));
        typed(&mut b, &[Key::plain(KeyCode::Home)]);
        typed(&mut b, &chars("@ada "));
        typed(&mut b, &[Key::plain(KeyCode::Enter)]);
        assert_eq!(b.text.field.text(), "@Ada please review");
        // Moving on into what was written closes the list.
        let mut b = with_people();
        typed(&mut b, &chars("please review"));
        typed(&mut b, &[Key::plain(KeyCode::Home)]);
        typed(&mut b, &chars("@"));
        typed(&mut b, &[Key::plain(KeyCode::Right)]);
        assert!(b.list.is_none());
        // Nor what was written right after the @.
        let mut b = with_people();
        typed(&mut b, &chars("please review"));
        typed(&mut b, &[Key::plain(KeyCode::Home)]);
        typed(&mut b, &chars("@ad"));
        typed(&mut b, &[Key::plain(KeyCode::Enter)]);
        assert_eq!(b.text.field.text(), "@Ada please review");
        let mut b = with_people();
        typed(&mut b, &chars("please review"));
        typed(&mut b, &[Key::plain(KeyCode::Home)]);
        typed(&mut b, &chars("@ada lo"));
        typed(&mut b, &[Key::plain(KeyCode::Enter)]);
        assert_eq!(b.text.field.text(), "@Ada please review");
        let mut b = with_people();
        typed(&mut b, &chars("hi @zz"));
        assert!(b.list.is_some());
        assert_eq!(sent(&mut b), ("hi @zz".into(), vec![]));
    }

    #[test]
    fn enter_waits_while_the_people_are_read() {
        let mut b = ReplyBox::new(reply(), "");
        typed(&mut b, &chars("hi @ad"));
        assert_eq!(
            b.key(Key::plain(KeyCode::Enter), &Look::default()),
            Step::Same
        );
        assert!(b.list.is_some());
        b.set_people(people());
        typed(&mut b, &[Key::plain(KeyCode::Enter)]);
        assert_eq!(b.text.field.text(), "hi @Ada ");
    }

    #[test]
    fn esc_closes_the_list_leaving_what_was_typed_and_enter_then_sends() {
        let mut b = with_people();
        typed(&mut b, &chars("@ad"));
        assert!(b.list.is_some());
        assert_eq!(
            b.key(Key::plain(KeyCode::Esc), &Look::default()),
            Step::Redraw
        );
        assert!(b.list.is_none());
        assert_eq!(sent(&mut b), ("@ad".into(), vec![]));
    }

    #[test]
    fn a_blank_before_any_match_or_the_cursor_leaving_the_word_closes_the_list() {
        let mut b = with_people();
        typed(&mut b, &chars("@zz"));
        assert!(b.list.is_some());
        typed(&mut b, &[Key::plain(KeyCode::Up)]);
        assert!(
            b.list.is_none(),
            "an arrow with no one listed moves the cursor"
        );
        let mut b = with_people();
        typed(&mut b, &chars("@zz"));
        typed(&mut b, &chars(" "));
        assert!(b.list.is_none());
        // Past a blank, only a name the words begin keeps it open.
        let mut b = with_people();
        typed(&mut b, &chars("thanks @ben so"));
        assert!(b.list.is_none());
        let mut b = with_people();
        typed(&mut b, &chars("@ada lo"));
        assert_eq!(shown(&b), ["Ada"]);
        let mut b = with_people();
        typed(&mut b, &chars("hi @ad"));
        typed(
            &mut b,
            &[Key::plain(KeyCode::Left), Key::plain(KeyCode::Left)],
        );
        assert!(b.list.is_some(), "still in the word, after its @");
        typed(&mut b, &[Key::plain(KeyCode::Left)]);
        assert!(b.list.is_none());
        // A blank straight after the @ closes it, whoever would match.
        let mut b = with_people();
        typed(&mut b, &chars("meet @ "));
        assert!(b.list.is_none());
        // A second @ opens a list of its own.
        let mut b = with_people();
        typed(&mut b, &chars("cc @ada @"));
        assert!(b.list.is_some());
        typed(&mut b, &chars("be"));
        assert_eq!(shown(&b), ["Ben"]);
        // Slack's @here is no one's name.
        let mut b = with_people();
        typed(&mut b, &chars("ping @here"));
        assert!(b.list.is_none());
        // Inside a word an @ is only typed.
        let mut b = with_people();
        typed(&mut b, &chars("me@ad"));
        assert!(b.list.is_none());
    }

    #[test]
    fn backspace_at_the_end_of_a_mention_takes_it_out_whole() {
        let mut b = ReplyBox::new(reply(), "cc @Ada").with_mentions(vec![ada()]);
        typed(&mut b, &[Key::plain(KeyCode::Backspace)]);
        assert_eq!(b.text.field.text(), "cc ");
        // A backspace inside it too.
        let mut b = ReplyBox::new(reply(), "cc @Ada").with_mentions(vec![ada()]);
        typed(
            &mut b,
            &[Key::plain(KeyCode::Left), Key::plain(KeyCode::Backspace)],
        );
        assert_eq!(b.text.field.text(), "cc ");
        // Typed again by hand, it is only text.
        typed(&mut b, &chars("@Ada"));
        typed(&mut b, &[Key::plain(KeyCode::Esc)]);
        assert_eq!(sent(&mut b), ("cc @Ada".into(), vec![]));
        // A name typed by hand is only text.
        let mut b = ReplyBox::new(reply(), "cc @Ada");
        typed(&mut b, &[Key::plain(KeyCode::Backspace)]);
        assert_eq!(b.text.field.text(), "cc @Ad");
        assert_eq!(sent(&mut b).1, vec![]);
    }

    #[test]
    fn without_a_sign_in_at_opens_nothing_and_the_last_row_says_mentions_need_one() {
        let mut b = ReplyBox::new(reply(), "");
        b.mentions_off(MENTIONS_NEED.into());
        assert!(!text_of(&mut b).contains(MENTIONS_NEED), "not before @");
        typed(&mut b, &chars("@ad"));
        assert!(b.list.is_none());
        let text = text_of(&mut b);
        assert!(text.contains(MENTIONS_NEED), "{text}");
        assert!(text.contains("as you, from your Slack sign-in"), "{text}");
        assert_eq!(sent(&mut b).0, "@ad");
    }

    #[test]
    fn the_list_is_drawn_under_its_at_and_a_click_on_a_row_inserts_it() {
        let look = Look::default();
        let mut b = with_people();
        typed(&mut b, &chars("hi @ad"));
        let mut buf = Buffer::empty(ratatui::layout::Rect::new(0, 0, 120, 40));
        b.draw(&mut buf, &look);
        let list = b.list_drawn.clone().expect("the list drawn");
        let (x, y) = b.text.screen_of(3, b.drawn.as_ref().unwrap()).unwrap();
        assert_eq!((list.outer.x, list.outer.y), (x - 1, y + 1));
        let row: String = (list.inner.x..list.inner.right())
            .map(|c| buf[(c, list.inner.y)].symbol().to_string())
            .collect();
        assert!(row.contains("Ada  Ada Lovelace · ada"), "{row}");
        let keys: String = (0..120)
            .map(|c| {
                buf[(c, b.drawn.as_ref().unwrap().outer.bottom() - 2)]
                    .symbol()
                    .to_string()
            })
            .collect();
        assert!(keys.contains("↑↓ move"), "{keys}");
        let click = Mouse {
            kind: crate::mux::input::MouseKind::Press,
            button: crate::mux::input::MouseButton::Left,
            col: list.inner.x + 4,
            row: list.inner.y + 1,
            mods: Mods::NONE,
        };
        b.mouse(click, &look);
        assert_eq!(b.text.field.text(), "hi @Adam ");
    }
}

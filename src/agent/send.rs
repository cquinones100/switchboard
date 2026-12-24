//! A command sent to a tab's Claude for you, from something standing in
//! front of it: the diff's "Show what it does when it runs", which sends
//! `/behavior-diff` (`switchboard send-claude`, the plugin API's
//! `ask::Claude::Send`). Unlike `/resolve-conflicts`, typed and left for
//! you to send, it is sent at once, so what is in the prompt is seen to
//! first: a draft is taken out, the command sent, and the draft typed back,
//! while a question or dialog, which Enter would answer, stops it with why.
//! A Claude that is working still gets it, queued as anything typed is.

use switchboard_ui::draw::width;

use super::screen::{self, Press};
use crate::mux::input::{Key, KeyCode, Mods};
use crate::mux::server::{Reply, Server};
use crate::mux::{PaneId, TabId};
use crate::remote::serve::Remote;

/// What Claude Code shows in its prompt for a long paste or an image, whose
/// content can't be read off the screen to type back; written without
/// spaces, since the box may wrap inside one.
const PLACEHOLDERS: [&str; 2] = ["[Pastedtext#", "[Image#"];

/// The columns of a prompt box that hold no text: its mark and margins.
const BOX_MARGIN: usize = 4;

impl Server {
    /// `send-claude`: `text` sent to the Claude of `tab`, shown or parked
    /// behind a tool, which gets its place back and the focus.
    pub(crate) fn send_claude(&mut self, tab: TabId, text: &str) -> Result<Reply, String> {
        let claude = self
            .panes_with_parked(tab)
            .into_iter()
            .find(|p| self.runs_claude(*p))
            .ok_or("No Claude in this tab.")?;
        // Read before what stands in its place is closed, which resizes it.
        let presses = self.sending(claude, text)?;
        for _ in 0..self.panes.len() {
            match self.in_front_of(claude).filter(|_| self.parked(claude)) {
                Some(tool) => self.kill_pane(tool),
                None => break,
            }
        }
        self.press(claude, presses);
        let clients: Vec<_> = self.clients.keys().copied().collect();
        for client in clients {
            self.uncover(client, claude);
        }
        self.focus_pane(claude);
        Ok(Reply::ok(""))
    }

    /// What sending `text` to the Claude in `pane` presses, or why nothing
    /// may be sent now.
    fn sending(&self, pane: PaneId, text: &str) -> Result<Vec<Press>, String> {
        let slot = self.panes.get(&pane).ok_or("No Claude in this tab.")?;
        let shown = slot.pane.text(0);
        let asking = self.part::<Remote>().asking(self, pane)
            || screen::footer_shown(&shown)
            || screen::dialog_in(&shown).is_some();
        if asking {
            return Err("Claude is asking you something: answer it first, then send this.".into());
        }
        // With no prompt box to read, a draft may be out of sight in it.
        if screen::scrolled_back(&shown) || !screen::shows_prompt_box(&shown) {
            return Err(
                "Claude's prompt isn't in sight: scroll to it first, then send this.".into(),
            );
        }
        let draft =
            screen::draft_rows(&shown, &slot.pane.typed_text(0)).map(|rows| rows.join("\n"));
        let bracketed = slot.pane.modes().bracketed_paste;
        sending_past(&shown, draft.as_deref(), text, slot.pane.size(), bracketed)
    }
}

/// The presses that send `text` past `draft` on `screen`, a pane `size`
/// (columns, rows) big: the draft cleared, `text` sent, the draft pasted
/// back. Refused, with why, for a draft that would not come back whole.
fn sending_past(
    screen: &str,
    draft: Option<&str>,
    text: &str,
    (cols, rows): (u16, u16),
    bracketed: bool,
) -> Result<Vec<Press>, String> {
    let enter = Press::Key(Key::new(KeyCode::Enter, Mods::NONE));
    let send = vec![Press::Text(text.to_string()), Press::Settle, enter];
    let Some(draft) = draft else {
        return Ok(screen::into_prompt(screen, send));
    };
    let back = unwrapped(draft, cols as usize);
    let solid: String = draft.split_whitespace().collect();
    let holds_a_placeholder = PLACEHOLDERS.iter().any(|p| solid.contains(p));
    // A box this tall may scroll, the rest of the draft out of sight.
    let may_scroll = draft.lines().count() > (rows / 3) as usize;
    let Some(back) = back.filter(|_| !holds_a_placeholder && !may_scroll && bracketed) else {
        return Err(
            "Claude's prompt holds a draft that can't be set aside whole: send it or clear it first."
                .into(),
        );
    };
    // Ctrl-U clears back from the cursor, so it goes to the line's end first.
    let mut clearing = screen::clearing(screen, draft);
    let typing_from = clearing
        .iter()
        .position(|p| matches!(p, Press::Key(_)))
        .unwrap_or(0);
    let to_the_end = Press::Key(Key::new(KeyCode::Char('e'), Mods::CTRL));
    clearing.insert(typing_from, to_the_end);
    Ok(clearing
        .into_iter()
        .chain([Press::Settle])
        .chain(send)
        .chain([Press::Settle, Press::Settle, Press::Paste(back)])
        .collect())
}

/// A draft read off a box `cols` wide with the lines the box wrapped joined
/// again: one the next line's first word would not have fitted on. None
/// where the box may have broken inside a word (a long address or path) or
/// carried a space over to the next line, which the screen doesn't tell.
fn unwrapped(draft: &str, cols: usize) -> Option<String> {
    let room = cols.saturating_sub(BOX_MARGIN);
    let mut out = String::new();
    let mut before = "";
    for (i, line) in draft.lines().enumerate() {
        let first = line.split(' ').next().unwrap_or("");
        let last = width(before);
        let last_word = before.rsplit(' ').next().unwrap_or("");
        let one_long_word =
            !first.is_empty() && !last_word.is_empty() && width(last_word) + width(first) >= room;
        let space_carried_over = line.starts_with(' ') && last + 1 >= room;
        if i > 0 && (one_long_word || space_carried_over) {
            return None;
        }
        let wrapped = !first.is_empty() && last > 0 && last + 1 + width(first) > room;
        if i > 0 {
            out.push(if wrapped { ' ' } else { '\n' });
        }
        out.push_str(line);
        before = line;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn past(draft: Option<&str>, bracketed: bool) -> Result<Vec<Press>, String> {
        sending_past("❯ ", draft, "/behavior-diff", (80, 30), bracketed)
    }

    #[test]
    fn an_empty_prompt_takes_the_command_and_enter() {
        let presses = past(None, true).unwrap();
        assert_eq!(presses[0], Press::Text("/behavior-diff".into()));
        assert!(matches!(presses.last(), Some(Press::Key(k)) if k.code == KeyCode::Enter));
    }

    #[test]
    fn a_draft_is_cleared_first_and_pasted_back_last() {
        let presses = past(Some("half a thought"), true).unwrap();
        assert!(matches!(&presses[0], Press::Key(k) if k.code == KeyCode::Char('e')));
        assert!(matches!(&presses[1], Press::Key(k) if k.code == KeyCode::Char('u')));
        assert_eq!(presses.last(), Some(&Press::Paste("half a thought".into())));
        let sent = presses
            .iter()
            .position(|p| *p == Press::Text("/behavior-diff".into()))
            .unwrap();
        assert!(sent > 0 && sent < presses.len() - 1);
    }

    #[test]
    fn a_draft_that_would_not_come_back_whole_stops_it() {
        assert!(past(Some("look at [Pasted text #1 +40 lines]"), true).is_err());
        assert!(past(Some("see [Image #2]"), true).is_err());
        // Wrapped inside one, at any of its spaces or within a word.
        for wrapped in [
            "[Pasted\ntext #1 +40 lines]",
            "[Pasted text\n#1]",
            "[Image\n#2]",
            "[Pas\nted text #1]",
        ] {
            assert!(past(Some(wrapped), true).is_err(), "{wrapped}");
        }
        assert!(past(Some(&"line\n".repeat(11)), true).is_err());
        // Outside bracketed paste its line breaks would send it.
        assert!(past(Some("half a thought"), false).is_err());
    }

    #[test]
    fn lines_the_box_wrapped_are_joined_and_your_own_breaks_kept() {
        let joined = |draft: &str| unwrapped(draft, 20).unwrap();
        assert_eq!(joined("one two three\nfour"), "one two three four");
        assert_eq!(joined("one\ntwo"), "one\ntwo");
        assert_eq!(joined("one\n\ntwo"), "one\n\ntwo");
        assert_eq!(joined("def f():\n    return 1"), "def f():\n    return 1");
    }

    #[test]
    fn a_word_the_box_broke_in_two_stops_it() {
        assert_eq!(unwrapped("see example.com/a\n/long/path", 20), None);
        assert_eq!(unwrapped("sixteen columns.\n carried", 20), None);
    }
}

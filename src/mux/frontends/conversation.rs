//! A Claude's conversation, read from its transcript off the server's task
//! as the phone's channel reads it (src/remote/turns.rs, looks.rs): its last
//! turns whole, the messages added to it as they are written, and the turns
//! before when asked for. A transcript is looked at again as the workspace
//! changes, at most every `EVERY`, and read only once it has grown.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime};

use switchboard_protocol::RequestId;
use switchboard_protocol::server::{Change, Reply};
use switchboard_protocol::state::{Conversation, Part as Followed, Said, Who};

use super::limits::Audience;
use super::state::{Now, pane_id, pictures, shows_looks, tab_id};
use super::{ConnectionId, Frontends, FrontendsEvent};
use crate::mux::part::Ctx;
use crate::mux::server::{Event, Server};
use crate::mux::{PaneId, TabId};
use crate::remote::looks::{self, Look};
use crate::remote::turns::{self, Message};

const EVERY: Duration = Duration::from_millis(500);

/// The messages one line of a transcript can hold, for a place of its own
/// for each: a line's offset, then its place among the line's.
const IN_A_LINE: u64 = 1000;

/// A pane's conversation as it was last read.
#[derive(Default)]
pub(super) struct Known {
    is: Option<Conversation>,
    /// What it was read from.
    of: Option<Stamp>,
    looked: Option<Instant>,
    reading: bool,
}

/// A transcript as it was: read again once any of it differs.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Stamp {
    file: PathBuf,
    size: u64,
    written: Option<SystemTime>,
    looks: Vec<Look>,
    shows_pictures: bool,
    senders: Senders,
}

/// The tabs' Claudes by their addresses, which name a message's sender.
type Senders = Vec<(String, TabId, String)>;

#[derive(Debug)]
pub struct Read {
    of: (Audience, PaneId),
    /// None when nothing changed, or it couldn't be read.
    read: Option<(Stamp, Conversation)>,
}

fn who(message: &Message, senders: &Senders) -> Who {
    match message.who {
        "you" => Who::You,
        "tab" => {
            let sender = senders
                .iter()
                .find(|(address, ..)| !address.is_empty() && *address == message.from);
            Who::Tab {
                tab: sender.map(|(_, tab, _)| tab_id(*tab)),
                name: sender.map_or("Another tab".into(), |(.., name)| name.clone()),
            }
        }
        "tool" => Who::Tool,
        "error" => Who::Error,
        "look" => Who::Showed,
        "task" => Who::Task,
        "turn" => Who::Report,
        _ => Who::Claude,
    }
}

fn said(messages: Vec<Message>, senders: &Senders) -> Vec<Said> {
    let mut out: Vec<Said> = Vec::new();
    for message in messages {
        let line = message.offset * IN_A_LINE;
        let place = out.last().map_or(line, |last| line.max(last.place + 1));
        out.push(Said {
            place,
            who: who(&message, senders),
            pictures: pictures(&message.images, &message.titles),
            at: Some(message.at).filter(|at| *at != 0),
            queued: message.queued,
            text: message.text,
        });
    }
    out
}

/// The turns that end before `before`, a byte of the transcript, or at its
/// end, with the pictures shown in them: those shown since the turns after
/// them began belong to those.
fn window(
    file: &Path,
    before: Option<u64>,
    looks: &[Look],
    senders: &Senders,
) -> std::io::Result<(Vec<Said>, u64, bool)> {
    let w = turns::window(file, before)?;
    let until = match before {
        Some(before) => turns::first_time(file, before)?,
        None => None,
    };
    let messages = looks::merge(w.messages, looks, w.from, w.earlier, until);
    Ok((said(messages, senders), w.from * IN_A_LINE, w.earlier))
}

/// Reads a pane's conversation when its transcript is no longer `was`.
fn read(of: (Audience, PaneId), mut is: Stamp, was: Option<Stamp>) -> Read {
    let nothing = Read { of, read: None };
    let Ok(about) = std::fs::metadata(&is.file) else {
        return nothing;
    };
    is.size = about.len();
    is.written = about.modified().ok();
    if was.as_ref() == Some(&is) {
        return nothing;
    }
    let Ok((messages, from, earlier)) = window(&is.file, None, &is.looks, &is.senders) else {
        return nothing;
    };
    let conversation = Conversation {
        pane: pane_id(of.1),
        id: is
            .file
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default(),
        file: Some(is.file.to_string_lossy().into_owned()),
        messages,
        from,
        earlier,
        shows_pictures: is.shows_pictures,
    };
    Read {
        of,
        read: Some((is, conversation)),
    }
}

/// What takes a conversation to what it is now: the messages added to its
/// end, or all of it when anything before them differs. Turns that have only
/// left the window's start aren't a change: a frontend keeps them.
pub(super) fn change(was: &Conversation, is: &Conversation) -> Option<Change> {
    let whole = || {
        Some(Change::Whole {
            part: switchboard_protocol::state::Holds::Conversation {
                conversation: is.clone(),
            },
        })
    };
    if (&was.id, &was.file, was.shows_pictures) != (&is.id, &is.file, is.shows_pictures)
        || is.from < was.from
    {
        return whole();
    }
    let kept: Vec<&Said> = was.messages.iter().filter(|m| m.place >= is.from).collect();
    let is_added_to = is.messages.len() >= kept.len()
        && kept.iter().zip(&is.messages).all(|(was, is)| *was == is);
    if !is_added_to || (kept.is_empty() && !was.messages.is_empty()) {
        return whole();
    }
    let messages = is.messages[kept.len()..].to_vec();
    (!messages.is_empty()).then_some(Change::Said {
        pane: is.pane.clone(),
        messages,
    })
}

impl Server {
    fn senders(&self) -> Senders {
        self.sidebar_all_tabs()
            .into_iter()
            .filter_map(|t| {
                let row = self.sidebar_row(t.claude_pane?)?;
                let socket = row.session.as_ref()?.socket.as_ref()?;
                let name = format!("{} {}", t.index, t.name);
                Some((format!("uds:{socket}"), t.id, name.trim().to_string()))
            })
            .collect()
    }

    fn transcript_now(&self, audience: Audience, pane: PaneId) -> Option<Stamp> {
        Some(Stamp {
            file: self.sidebar_row(pane)?.transcript.clone()?,
            size: 0,
            written: None,
            looks: self.looks_in(audience, pane),
            shows_pictures: shows_looks(audience),
            senders: self.senders(),
        })
    }

    /// A pane's conversation as last read, looked at again in the
    /// background; one with no transcript yet is empty.
    pub(super) fn conversation_part(
        &mut self,
        audience: Audience,
        pane: PaneId,
        _now: &mut Now,
    ) -> Option<Conversation> {
        self.seen_pane(audience, pane).ok()?;
        let Some(is) = self.transcript_now(audience, pane) else {
            return Some(Conversation {
                pane: pane_id(pane),
                id: String::new(),
                file: None,
                messages: Vec::new(),
                from: 0,
                earlier: false,
                shows_pictures: shows_looks(audience),
            });
        };
        let known = self
            .part_mut::<Frontends>()
            .conversations
            .entry((audience, pane))
            .or_default();
        let is_due = !known.reading && known.looked.is_none_or(|at| at.elapsed() >= EVERY);
        // The last conversation isn't the one now in the pane.
        let was_of_it = known.of.as_ref().is_some_and(|of| of.file == is.file);
        let shown = known.is.clone().filter(|_| was_of_it);
        if is_due {
            known.reading = true;
            known.looked = Some(Instant::now());
            let was = known.of.clone();
            let tx = self.tx.clone();
            tokio::task::spawn_blocking(move || {
                let read = FrontendsEvent::Conversation(read((audience, pane), is, was));
                let _ = tx.send(Event::to::<Frontends>(read));
            });
        }
        shown
    }

    pub(super) fn conversation_read(&mut self, done: Read) {
        let f = self.part_mut::<Frontends>();
        let Some(known) = f.conversations.get_mut(&done.of) else {
            return;
        };
        known.reading = false;
        let Some((of, conversation)) = done.read else {
            return;
        };
        known.of = Some(of);
        known.is = Some(conversation);
        let (audience, pane) = done.of;
        let part = Followed::Conversation {
            pane: pane_id(pane),
        };
        let f = self.part::<Frontends>();
        if f.keeps(&part) || !f.followers(audience, &part).is_empty() {
            self.frontends_work_out(audience, &part, &mut Now::default());
        }
    }

    pub(super) fn conversation_before(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        request: RequestId,
        pane: PaneId,
        before: u64,
    ) -> Result<Option<Reply>, String> {
        let part = Followed::Conversation {
            pane: pane_id(pane),
        };
        self.may_follow(audience, &part)?;
        let now = self
            .transcript_now(audience, pane)
            .ok_or("That Claude has no conversation yet.")?;
        self.frontend_reads(to, request, move || {
            let at = before / IN_A_LINE;
            let (messages, from, earlier) =
                window(&now.file, Some(at), &now.looks, &now.senders)
                    .map_err(|_| "The conversation couldn't be read.".to_string())?;
            Ok(Reply::Earlier {
                pane: pane_id(pane),
                messages,
                from,
                earlier,
            })
        });
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(place: u64, text: &str) -> Said {
        Said {
            place,
            who: Who::Claude,
            text: text.into(),
            pictures: Vec::new(),
            at: None,
            queued: false,
        }
    }

    fn conversation(from: u64, messages: Vec<Said>) -> Conversation {
        Conversation {
            pane: switchboard_protocol::PaneId(1),
            id: "a".into(),
            file: None,
            messages,
            from,
            earlier: from > 0,
            shows_pictures: true,
        }
    }

    #[test]
    fn pictures_turned_off_send_it_whole_though_none_is_in_these_turns() {
        let was = conversation(20, vec![message(20, "hi")]);
        let is = Conversation {
            shows_pictures: false,
            ..was.clone()
        };
        assert!(matches!(change(&was, &is), Some(Change::Whole { .. })));
        assert_eq!(change(&is, &is), None);
    }

    #[test]
    fn earlier_turns_leave_the_pictures_shown_since_to_the_turns_after() {
        let tmp = crate::mux::socket::testing::TempDir::new();
        let file = tmp.path().join("s.jsonl");
        let line = |minute: u32, text: &str| {
            let at = format!("2026-01-01T10:{minute:02}:00Z");
            let said = serde_json::json!({ "content": text });
            let line = serde_json::json!({ "type": "user", "timestamp": at, "message": said });
            format!("{line}\n")
        };
        let lines = [line(1, "one"), line(3, "two"), line(5, "three")];
        std::fs::write(&file, lines.concat()).unwrap();
        let start = turns::first_time(&file, 0).unwrap().unwrap();
        let look = |minutes: i64| Look {
            at: start + minutes * 60_000,
            images: vec![format!("{minutes}.png")],
            titles: vec!["tab-1 a.png".into()],
            before_after: false,
        };
        // Shown after "one", after "two" and after "three".
        let looks = [look(1), look(3), look(5)];
        let shown = |before: usize| -> Vec<String> {
            let before = lines[..before].concat().len() as u64;
            let (messages, ..) = window(&file, Some(before), &looks, &Vec::new()).unwrap();
            let pictures = messages.iter().flat_map(|m| &m.pictures);
            pictures.map(|p| p.id.0.clone()).collect()
        };
        assert_eq!(shown(2), ["1.png", "3.png"]);
        assert_eq!(shown(1), ["1.png"]);
    }

    #[test]
    fn only_the_messages_added_are_sent() {
        let was = conversation(0, vec![message(0, "one"), message(5, "two")]);
        let is = conversation(5, vec![message(5, "two"), message(9, "three")]);
        let added = change(&was, &is);
        assert_eq!(
            added,
            Some(Change::Said {
                pane: was.pane.clone(),
                messages: vec![message(9, "three")]
            })
        );
        // Turns gone from the window alone are no change.
        let shorter = conversation(5, vec![message(5, "two")]);
        assert_eq!(change(&was, &shorter), None);
    }

    #[test]
    fn a_message_that_changed_sends_the_conversation_whole() {
        let was = conversation(0, vec![message(0, "one"), message(5, "tw")]);
        let is = conversation(0, vec![message(0, "one"), message(5, "two")]);
        assert!(matches!(change(&was, &is), Some(Change::Whole { .. })));
    }

    #[test]
    fn messages_of_one_line_have_places_of_their_own_in_order() {
        let of = |offset: u64| Message {
            who: "claude",
            text: "x".into(),
            images: Vec::new(),
            titles: Vec::new(),
            at: 0,
            from: String::new(),
            queued: false,
            offset,
        };
        let places: Vec<u64> = said(vec![of(3), of(3), of(8)], &Vec::new())
            .iter()
            .map(|m| m.place)
            .collect();
        assert_eq!(places, [3000, 3001, 8000]);
    }
}

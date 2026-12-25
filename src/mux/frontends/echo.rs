//! Keys and pastes typed in a pane, whose echo is sent at once rather than
//! held to `FRAME`. Each lets one screen of its own pane skip the limit: the
//! first the pane draws after it, if that comes within `ECHO`. When that one
//! left the cursor where it was, as a frame of Claude's spinner drawn just
//! before the echo does, the first that moves it skips the limit too. It counts
//! wherever it was typed, over the native protocol, the core protocol or in
//! a terminal: what a person types for the program of a followed pane is
//! written by `Server::type_into`. What is written for them is not (a reply
//! or an answer sent to a Claude, `send-keys`), nor what is typed in the
//! coordinator's box, which no frontend follows as a screen.

use std::collections::{HashMap, VecDeque};
use std::time::{Duration, Instant};

use super::Frontends;
use crate::mux::PaneId;
use crate::mux::input::PaneModes;
use crate::mux::pane::Pane;
use crate::mux::server::Server;

/// How long a key waits for its echo: long enough for a shell on another
/// computer, short enough that a key with none lets nothing unrelated through.
const ECHO: Duration = Duration::from_millis(250);

struct Key {
    at: Instant,
    /// The pane's version (`Pane::version`) as it was typed: what is drawn at
    /// that version was there before it.
    version: u64,
    /// Where the cursor was as it was typed.
    cursor: Option<(u16, u16)>,
    /// Whether a screen was sent since with the cursor still there.
    is_sent_unmoved: bool,
}

impl Key {
    fn is_waiting(&self, now: Instant) -> bool {
        now.duration_since(self.at) < ECHO
    }

    fn is_moved(&self, drawn: Drawn) -> bool {
        drawn.cursor.is_some() && drawn.cursor != self.cursor
    }

    fn may_have_echo_in(&self, drawn: Drawn) -> bool {
        self.version != drawn.version && (!self.is_sent_unmoved || self.is_moved(drawn))
    }
}

/// What a pane shows.
#[derive(Clone, Copy)]
pub(super) struct Drawn {
    pub version: u64,
    pub cursor: Option<(u16, u16)>,
}

impl Drawn {
    pub fn by(pane: &Pane) -> Drawn {
        Drawn {
            version: pane.version(),
            cursor: pane.live_cursor(),
        }
    }
}

/// The keys whose echo hasn't been sent, by their pane, oldest first.
#[derive(Default)]
pub(super) struct Typed(HashMap<PaneId, VecDeque<Key>>);

impl Typed {
    fn add(&mut self, pane: PaneId, drawn: Drawn, now: Instant) {
        let keys = self.0.entry(pane).or_default();
        keys.retain(|key| key.is_waiting(now));
        keys.push_back(Key {
            at: now,
            version: drawn.version,
            cursor: drawn.cursor,
            is_sent_unmoved: false,
        });
    }

    /// Whether what a pane has drawn may be a key's echo.
    pub fn is_echo(&self, pane: PaneId, drawn: Drawn, now: Instant) -> bool {
        let mut keys = self.0.get(&pane).into_iter().flatten();
        keys.any(|key| key.is_waiting(now) && key.may_have_echo_in(drawn))
    }

    /// A pane's screen was sent as `drawn`: the oldest key it could be the
    /// echo of has had it, or, the cursor unmoved, waits for one that moves it.
    pub fn sent(&mut self, pane: PaneId, drawn: Drawn, now: Instant) {
        let Some(keys) = self.0.get_mut(&pane) else {
            return;
        };
        keys.retain(|key| key.is_waiting(now));
        if let Some(at) = keys.iter().position(|key| key.may_have_echo_in(drawn)) {
            if keys[at].is_moved(drawn) {
                keys.remove(at);
                // Theirs moves it from here.
                for key in keys.iter_mut() {
                    key.cursor = drawn.cursor;
                }
            } else {
                keys[at].is_sent_unmoved = true;
            }
        }
        if keys.is_empty() {
            self.0.remove(&pane);
        }
    }

    pub fn forget(&mut self, pane: PaneId) {
        self.0.remove(&pane);
    }
}

impl Server {
    /// Writes a key or a paste to a pane's program, as `encode` gives it for
    /// the pane's modes.
    pub(crate) fn type_into(&mut self, pane: PaneId, encode: &dyn Fn(&PaneModes) -> Vec<u8>) {
        let Some(slot) = self.panes.get_mut(&pane) else {
            return;
        };
        let bytes = encode(&slot.pane.modes());
        if bytes.is_empty() {
            return;
        }
        let _ = slot.pane.write(&bytes);
        let drawn = Drawn::by(&slot.pane);
        let typed = &mut self.part_mut::<Frontends>().typed;
        typed.add(pane, drawn, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANE: PaneId = PaneId(1);

    /// Drawn with the cursor hidden.
    fn at(version: u64) -> Drawn {
        Drawn {
            version,
            cursor: None,
        }
    }

    fn with_cursor(version: u64, col: u16) -> Drawn {
        Drawn {
            version,
            cursor: Some((col, 0)),
        }
    }

    #[test]
    fn a_screen_that_leaves_the_cursor_keeps_the_one_that_moves_it_for_the_echo() {
        let now = Instant::now();
        let mut typed = Typed::default();
        typed.add(PANE, with_cursor(5, 2), now);
        let spinner = with_cursor(6, 2);
        assert!(typed.is_echo(PANE, spinner, now), "the first drawn");
        typed.sent(PANE, spinner, now);
        assert!(!typed.is_echo(PANE, with_cursor(7, 2), now));
        let echo = with_cursor(8, 3);
        assert!(typed.is_echo(PANE, echo, now));
        typed.sent(PANE, echo, now);
        assert!(!typed.is_echo(PANE, with_cursor(9, 4), now));
    }

    #[test]
    fn a_key_typed_before_the_last_ones_echo_waits_for_its_own() {
        let now = Instant::now();
        let mut typed = Typed::default();
        typed.add(PANE, with_cursor(5, 2), now);
        typed.add(PANE, with_cursor(5, 2), now);
        typed.sent(PANE, with_cursor(6, 3), now);
        let spinner = with_cursor(7, 3);
        typed.sent(PANE, spinner, now);
        assert!(typed.is_echo(PANE, with_cursor(8, 4), now));
    }

    #[test]
    fn a_key_lets_one_later_screen_of_its_own_pane_through() {
        let now = Instant::now();
        let mut typed = Typed::default();
        typed.add(PANE, at(5), now);
        assert!(!typed.is_echo(PANE, at(5), now), "drawn before the key");
        assert!(!typed.is_echo(PaneId(2), at(6), now), "another pane's");
        typed.sent(PANE, at(5), now);
        assert!(typed.is_echo(PANE, at(6), now));
        typed.sent(PANE, at(6), now);
        assert!(!typed.is_echo(PANE, at(7), now));
    }

    #[test]
    fn each_of_two_keys_has_its_own() {
        let now = Instant::now();
        let mut typed = Typed::default();
        typed.add(PANE, at(5), now);
        typed.add(PANE, at(5), now);
        typed.sent(PANE, at(6), now);
        assert!(typed.is_echo(PANE, at(7), now));
        typed.sent(PANE, at(7), now);
        assert!(!typed.is_echo(PANE, at(8), now));
    }

    #[test]
    fn a_key_with_no_echo_is_dropped() {
        let now = Instant::now();
        let mut typed = Typed::default();
        typed.add(PANE, at(5), now);
        assert!(!typed.is_echo(PANE, at(6), now + ECHO));
    }
}

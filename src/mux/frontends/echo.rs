//! Keys and pastes typed in a pane, whose echo is sent at once rather than
//! held to `FRAME`. Each lets one screen of its own pane skip the limit: the
//! first the pane draws after it, if that comes within `ECHO`. It counts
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
use crate::mux::server::Server;

/// How long a key waits for its echo: long enough for a shell on another
/// computer, short enough that a key with none lets nothing unrelated through.
const ECHO: Duration = Duration::from_millis(250);

struct Key {
    at: Instant,
    /// The pane's version (`Pane::version`) as it was typed: what is drawn at
    /// that version was there before it.
    version: u64,
}

impl Key {
    fn is_waiting(&self, now: Instant) -> bool {
        now.duration_since(self.at) < ECHO
    }
}

/// The keys whose echo hasn't been sent, by their pane, oldest first.
#[derive(Default)]
pub(super) struct Typed(HashMap<PaneId, VecDeque<Key>>);

impl Typed {
    fn add(&mut self, pane: PaneId, version: u64, now: Instant) {
        let keys = self.0.entry(pane).or_default();
        keys.retain(|key| key.is_waiting(now));
        keys.push_back(Key { at: now, version });
    }

    /// Whether what a pane has drawn, now at `version`, is a key's echo.
    pub fn is_echo(&self, pane: PaneId, version: u64, now: Instant) -> bool {
        let mut keys = self.0.get(&pane).into_iter().flatten();
        keys.find(|key| key.is_waiting(now))
            .is_some_and(|key| key.version != version)
    }

    /// A pane's screen was sent at `version`: the oldest key it could be the
    /// echo of has had it.
    pub fn sent(&mut self, pane: PaneId, version: u64, now: Instant) {
        let Some(keys) = self.0.get_mut(&pane) else {
            return;
        };
        keys.retain(|key| key.is_waiting(now));
        if keys.front().is_some_and(|key| key.version != version) {
            keys.pop_front();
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
        let version = slot.pane.version();
        let typed = &mut self.part_mut::<Frontends>().typed;
        typed.add(pane, version, Instant::now());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANE: PaneId = PaneId(1);

    #[test]
    fn a_key_lets_one_later_screen_of_its_own_pane_through() {
        let now = Instant::now();
        let mut typed = Typed::default();
        typed.add(PANE, 5, now);
        assert!(!typed.is_echo(PANE, 5, now), "drawn before the key");
        assert!(!typed.is_echo(PaneId(2), 6, now), "another pane's");
        typed.sent(PANE, 5, now);
        assert!(typed.is_echo(PANE, 6, now));
        typed.sent(PANE, 6, now);
        assert!(!typed.is_echo(PANE, 7, now));
    }

    #[test]
    fn each_of_two_keys_has_its_own() {
        let now = Instant::now();
        let mut typed = Typed::default();
        typed.add(PANE, 5, now);
        typed.add(PANE, 5, now);
        typed.sent(PANE, 6, now);
        assert!(typed.is_echo(PANE, 7, now));
        typed.sent(PANE, 7, now);
        assert!(!typed.is_echo(PANE, 8, now));
    }

    #[test]
    fn a_key_with_no_echo_is_dropped() {
        let now = Instant::now();
        let mut typed = Typed::default();
        typed.add(PANE, 5, now);
        assert!(!typed.is_echo(PANE, 6, now + ECHO));
    }
}

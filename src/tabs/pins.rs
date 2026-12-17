//! A tab pinned to its number: the open tab marked with its `@tab_number_pinned`
//! option, saved with the layout and handed over as every tab option is, so
//! the pin goes wherever the tab's number goes; and, once it closes, a line
//! in `pinned-tabs.json` in the state directory holding its number, which no
//! new tab takes (`Server::number_tabs`) until it is reopened from the
//! Reopen view (matched by its Claude session, else by its name and
//! directory), unpinned, removed from that view, past the closings its log keeps,
//! or brought back open by a restart.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::util;

/// The tab option a pinned tab carries.
pub const OPTION: &str = "@tab_number_pinned";

/// Whether a tab's options pin its number.
pub fn is_pinned(opts: &BTreeMap<String, String>) -> bool {
    opts.get(OPTION).is_some_and(|v| v == "1")
}

fn file(state: &Path) -> PathBuf {
    state.join("pinned-tabs.json")
}

/// A closed pinned tab: the number it holds, and what it is known by as it
/// reopens.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pin {
    pub number: usize,
    /// When its tab closed, in ms: its closing's `at` in the log, which
    /// tells it from another closed tab of the same name and directory.
    #[serde(default)]
    pub closed: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
    #[serde(default)]
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<PathBuf>,
}

impl Pin {
    /// Whether the tab closed at `closed` (its closing's time, when it
    /// comes from the log) with this Claude session, name and directory is
    /// this one: by its session when the pinned tab had one, whichever of
    /// the conversation's closings it is; else by the closing itself when
    /// both know it, as two shells of one name in one directory are told
    /// apart; else by its name and directory, for a tab with no session
    /// alone.
    pub fn is_of(
        &self,
        closed: Option<i64>,
        session: Option<&str>,
        name: &str,
        path: Option<&Path>,
    ) -> bool {
        match self.session.as_deref() {
            Some(own) => session == Some(own),
            None if self.closed != 0 && closed.is_some() => closed == Some(self.closed),
            None => {
                session.is_none()
                    && !self.name.is_empty()
                    && self.name == name
                    && self.path.as_deref() == path
            }
        }
    }
}

/// The closed pinned tabs, read from the state directory the first time
/// they are asked for and written whole on each change.
#[derive(Debug, Default)]
pub struct Pins {
    list: Option<Vec<Pin>>,
}

impl Pins {
    fn load(&mut self, state: &Path) -> &mut Vec<Pin> {
        self.list.get_or_insert_with(|| {
            util::read_text(file(state))
                .and_then(|text| serde_json::from_str(&text).ok())
                .unwrap_or_default()
        })
    }

    fn save(&mut self, state: &Path) {
        let list = self.load(state).clone();
        let _ = util::write_atomic(file(state), util::json_compact(&list));
    }

    /// The numbers the closed pinned tabs hold.
    pub fn numbers(&mut self, state: &Path) -> Vec<usize> {
        self.load(state).iter().map(|p| p.number).collect()
    }

    /// The closed pinned tab holding `n`.
    pub fn holding(&mut self, state: &Path, n: usize) -> Option<Pin> {
        self.load(state).iter().find(|p| p.number == n).cloned()
    }

    /// A pinned tab closed, holding its number in place of any other.
    pub fn keep(&mut self, state: &Path, pin: Pin) {
        let list = self.load(state);
        list.retain(|p| p.number != pin.number);
        list.push(pin);
        list.sort_by_key(|p| p.number);
        self.save(state);
    }

    /// The pin of the tab reopened with this session, name and directory,
    /// taken off the list.
    pub fn take(
        &mut self,
        state: &Path,
        closed: Option<i64>,
        session: Option<&str>,
        name: &str,
        path: Option<&Path>,
    ) -> Option<Pin> {
        let list = self.load(state);
        let at = list
            .iter()
            .position(|p| p.is_of(closed, session, name, path))?;
        let pin = list.remove(at);
        self.save(state);
        Some(pin)
    }

    /// Every closed pinned tab.
    pub fn list(&mut self, state: &Path) -> Vec<Pin> {
        self.load(state).clone()
    }

    /// The closed tab pinned to `n` unpinned, its number free again.
    pub fn free(&mut self, state: &Path, n: usize) -> Option<Pin> {
        let list = self.load(state);
        let at = list.iter().position(|p| p.number == n)?;
        let pin = list.remove(at);
        self.save(state);
        Some(pin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "sb-pins-{name}-{}-{}",
            std::process::id(),
            util::now_ms()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn pin(number: usize, session: Option<&str>, name: &str, path: &str) -> Pin {
        Pin {
            number,
            closed: 0,
            session: session.map(str::to_string),
            name: name.into(),
            path: Some(path.into()),
        }
    }

    #[test]
    fn a_reopened_tab_is_matched_by_its_closing_else_its_session_else_its_name_and_directory() {
        let sb = Some(Path::new("/work/sb"));
        let p = pin(2, Some("abc-1"), "planning", "/work/sb");
        assert!(p.is_of(
            None,
            Some("abc-1"),
            "renamed",
            Some(Path::new("/elsewhere"))
        ));
        assert!(!p.is_of(None, Some("other"), "planning", sb));
        assert!(
            !p.is_of(None, None, "planning", sb),
            "a shell of the same name and directory isn't the pinned Claude tab"
        );
        let shell = pin(3, None, "scratch", "/work/scratch");
        let scratch = Some(Path::new("/work/scratch"));
        assert!(shell.is_of(None, None, "scratch", scratch));
        assert!(
            !shell.is_of(None, Some("new"), "scratch", scratch),
            "a Claude tab of the same name and directory isn't the pinned shell"
        );
        assert!(!shell.is_of(None, None, "scratch", Some(Path::new("/work/other"))));
        let kept = Pin {
            closed: 1_000,
            ..shell.clone()
        };
        assert!(kept.is_of(Some(1_000), None, "scratch", scratch));
        assert!(
            !kept.is_of(Some(2_000), None, "scratch", scratch),
            "another closing of the same name and directory"
        );
    }

    #[test]
    fn pins_are_kept_across_reads_and_taken_or_freed_once() {
        let state = temp("keep");
        let mut pins = Pins::default();
        pins.keep(&state, pin(2, Some("abc-1"), "planning", "/work/sb"));
        pins.keep(&state, pin(5, None, "scratch", "/work/scratch"));
        let mut again = Pins::default();
        assert_eq!(again.numbers(&state), [2, 5], "read back from the file");
        assert_eq!(
            again
                .take(&state, None, Some("abc-1"), "", None)
                .map(|p| p.number),
            Some(2)
        );
        assert_eq!(again.take(&state, None, Some("abc-1"), "", None), None);
        assert_eq!(
            again.free(&state, 5).map(|p| p.name),
            Some("scratch".into())
        );
        assert!(Pins::default().numbers(&state).is_empty());
    }
}

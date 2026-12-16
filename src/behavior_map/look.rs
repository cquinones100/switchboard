//! Whether each tab has a behavior map, for the top bar's `M-m Map` and the
//! side panel's "Behavior map" row: looked for every `LOOK_EVERY` while you
//! are at the computer, in a task of its own, since it reads each tab's
//! directory and history, which neither the drawing path nor the server's
//! task may. A tab has one when the view would show an event for the
//! directory M-m opens (`ViewDir::resolve`, `history::folder`,
//! `history::has_event`). An answer may be a look old: M-m finds the
//! directory again as it is pressed. Kept in the views' part (`Views`), off
//! with Settings' `behavior_map`, and not handed over at an upgrade, since
//! the new build looks on its first tick.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use super::history;
use crate::mux::TabId;
use crate::mux::part::Ctx;
use crate::mux::server::{Event, Server};
use crate::settings::{self, Key};
use crate::sources::schedule::SLACK;
use crate::views::{Views, ViewsEvent};

/// How often the tabs are looked at.
const LOOK_EVERY: Duration = Duration::from_secs(10);

/// What the last look found.
#[derive(Default)]
pub struct Maps {
    looked: Option<Instant>,
    /// A look still runs, so the next waits for it.
    running: bool,
    has: HashSet<TabId>,
}

impl Maps {
    /// Whether the directory M-m opens for the tab has a map.
    pub fn has(&self, tab: TabId) -> bool {
        self.has.contains(&tab)
    }

    /// On every tick: a look started when one is due.
    pub fn tick(&mut self, ctx: &mut dyn Ctx) {
        if !settings::is_on(Key::BEHAVIOR_MAP) {
            self.has.clear();
            self.looked = None;
            return;
        }
        let resting = self
            .looked
            .is_some_and(|at| at.elapsed() + SLACK < LOOK_EVERY);
        if self.running || resting || ctx.away_now() {
            return;
        }
        let tabs: Vec<_> = ctx
            .sessions()
            .iter()
            .flat_map(|s| s.tabs.iter().copied())
            .filter_map(|tab| Some((tab, ctx.view_dir(tab, ctx.tab(tab)?.active))))
            .collect();
        self.running = true;
        self.looked = Some(Instant::now());
        let tx = ctx.queue();
        tokio::spawn(async move {
            let look = tokio::task::spawn_blocking(move || {
                found(tabs.iter().map(|(tab, dir)| (*tab, dir.resolve())))
            });
            // Answered even when the look fails, so the next one runs.
            let has = look.await.ok();
            let _ = tx.send(Event::to::<Views>(ViewsEvent::Maps(has)));
        });
    }

    /// A look's answer, kept unless the setting was turned off meanwhile,
    /// the last one staying when the look failed (`None`); the clients showing a tab it changed are drawn again.
    pub fn answer(&mut self, ctx: &mut dyn Ctx, has: Option<HashSet<TabId>>) {
        self.running = false;
        let Some(has) = has.filter(|_| settings::is_on(Key::BEHAVIOR_MAP)) else {
            return;
        };
        let before = std::mem::replace(&mut self.has, has);
        for tab in before.symmetric_difference(&self.has) {
            ctx.dirty_tab(*tab);
        }
    }
}

/// The tabs whose directory has a map, each directory read once.
fn found(tabs: impl Iterator<Item = (TabId, PathBuf)>) -> HashSet<TabId> {
    let mut read: HashMap<PathBuf, bool> = HashMap::new();
    tabs.filter(|(_, dir)| match read.get(dir) {
        Some(has) => *has,
        None => {
            let has = has_map(dir);
            read.insert(dir.clone(), has);
            has
        }
    })
    .map(|(tab, _)| tab)
    .collect()
}

/// Whether the view opened on `dir` would have an event to show.
fn has_map(dir: &Path) -> bool {
    history::has_event(&history::folder(dir, None).join(history::HISTORY))
}

impl Server {
    /// Whether the tab's `M-m Map` is lit, a map open in it; `None` when it
    /// has no such key: no map open and none to open, or the setting off.
    pub fn tab_map(&self, tab: TabId) -> Option<bool> {
        let open = super::serve::open_in(self, tab).is_some();
        let shown =
            settings::is_on(Key::BEHAVIOR_MAP) && (open || self.part::<Views>().maps.has(tab));
        shown.then_some(open)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Task(PathBuf);

    impl Task {
        fn new(name: &str) -> Task {
            let dir =
                std::env::temp_dir().join(format!("sb-map-look-{name}-{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Task(dir)
        }

        fn write(&self, folder: &str, text: &str, at: u64) {
            let folder = self.0.join(folder);
            std::fs::create_dir_all(&folder).unwrap();
            let file = folder.join(history::HISTORY);
            std::fs::write(&file, text).unwrap();
            let at = std::time::UNIX_EPOCH + Duration::from_secs(at);
            std::fs::File::options()
                .write(true)
                .open(&file)
                .unwrap()
                .set_modified(at)
                .unwrap();
        }
    }

    impl Drop for Task {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    const EVENT: &str = r#"{"seq":1,"at":0,"kind":"added","summary":"Found","affected":[],"map":{"outcome":"It works","nodes":[{"id":"B1","label":"A behavior","status":"red"}],"edges":[],"groups":[],"current":"B1","state":"active"}}"#;

    #[test]
    fn a_map_in_a_subfolder_is_not_its_parents() {
        let task = Task::new("parent");
        task.write("sub/.behaviour-map", EVENT, 10);
        assert!(has_map(&task.0.join("sub")));
        assert!(!has_map(&task.0));
    }

    #[test]
    fn a_newer_empty_history_hides_the_older_one_as_the_view_does() {
        let task = Task::new("empty");
        task.write(".behaviour-map", EVENT, 10);
        assert!(has_map(&task.0));
        task.write(".behaviour-map/prd-7", "", 20);
        assert!(!has_map(&task.0), "the view reads the newer one");
        task.write(".behaviour-map/prd-7", "", 5);
        assert!(has_map(&task.0));
    }

    #[test]
    fn a_line_that_is_no_event_is_passed_over() {
        let task = Task::new("cut");
        task.write(".behaviour-map", "{\"seq\":1,", 10);
        assert!(!has_map(&task.0));
        task.write(".behaviour-map", &format!("{{\"seq\":1,\n{EVENT}\n"), 10);
        assert!(has_map(&task.0));
    }
}

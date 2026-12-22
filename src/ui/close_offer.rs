//! A tab's close question, offering to remove the worktree it was in when
//! that worktree's work hasn't landed (src/worktree_sweep/offer.rs, boards
//! 222 and 223): the prefix's `&`, the palette's close, `M-w` with "Ask
//! before closing a pane" on, and mission control's "Close the tab" all ask
//! here. With Settings' `close_tab_offers_worktree_removal` on (and not in
//! `switchboard try`'s server), what the offer needs is read off the
//! server's task while the plain question waits, which the offer then
//! takes the place of: **Close the tab** (chosen as it opens), **Close and
//! remove the worktree** and **Cancel**, the programs running in its panes,
//! the worktree's path and what removing it would lose listed under them.
//! The plain question opens at once, so a key typed right after the one
//! that closes answers it, as before; with nothing to offer, it stays.
//!
//! Removing waits, off the task, for every pane the tab closed (parked ones
//! included) to end its program, reads again what the question was built
//! from (`offer::changed`) against the panes as they are then, and removes
//! the worktree only when nothing differs, saying through `say` what was
//! removed or why it was kept.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::mux::part::{Ctx, CtxExt};
use crate::mux::server::{ClientId, Event, Server};
use crate::mux::{PaneId, TabId};
use crate::ui::{Confirm, Menu, MenuOption, Outcome, Then, Ui, UiEvent};
use crate::worktree_sweep::offer::{self, Offer};

/// What happens once a yes has closed the tab.
pub enum Closed {
    /// A key's close: the tab killed, then this.
    Key(Box<dyn FnOnce(&mut Server) + Send>),
    /// Mission control's "Close the tab": its note says what closed.
    Mission(String),
}

/// What a yes closes the tab with, taken by whichever question is
/// answered: the plain one asked at once, or the offer that replaced it.
type Shared = Arc<Mutex<Option<Closed>>>;

/// The offer, read off the task, that takes the plain question's place.
pub struct Asked {
    question: String,
    programs: Vec<String>,
    found: Offer,
    closed: Shared,
    /// Where the click that asked was, so the offer opens beside it too.
    near: Option<(u16, u16)>,
}

/// The plain question's kind, which the offer looks for to take its place.
const PLAIN: &str = "close-tab";

/// How long the programs of a closed tab's panes have to end before the
/// worktree is kept rather than removed under them.
const ENDING: Duration = Duration::from_secs(10);

/// The options, in their order.
const CLOSE: usize = 0;
const REMOVE: usize = 1;

impl Server {
    /// The close question for `tab`, asked at once, so a key typed after
    /// the one that closes answers it as before; when the tab's panes are
    /// in a worktree, what removing it would lose is read off the task, and
    /// the offer takes the question's place while it is still unanswered.
    pub(crate) fn ask_close_tab(&mut self, client: ClientId, tab: TabId, closed: Closed) {
        if !self.tabs.contains_key(&tab) {
            return;
        }
        let question = format!(
            "Close tab {} {}?",
            self.tab_number(tab),
            self.tab_label(tab)
        );
        let programs: Vec<String> = self
            .panes_with_parked(tab)
            .into_iter()
            .filter_map(|p| self.running(p))
            .filter(|r| !r.is_empty())
            .collect();
        let closed: Shared = Arc::new(Mutex::new(Some(closed)));
        let then: Then = {
            let closed = closed.clone();
            Box::new(move |server, client, outcome| {
                let taken = closed.lock().unwrap_or_else(|e| e.into_inner()).take();
                if outcome == Outcome::Yes
                    && let Some(closed) = taken
                {
                    server.close_as_asked(client, tab, closed);
                }
            })
        };
        let plain = Confirm::new(question.clone())
            .list(programs.clone())
            .named(PLAIN);
        let near = self.clients.get(&client).and_then(|c| c.pressed_at);
        self.open(client, Box::new(plain), Some(then));
        let (dirs, pids, others) = self.dirs_of(tab);
        let in_a_worktree = !dirs.is_empty() && dirs.iter().all(|d| under_worktrees(d));
        if !crate::worktree_sweep::serve::offers()
            || !in_a_worktree
            || tokio::runtime::Handle::try_current().is_err()
        {
            return;
        }
        let github = crate::settings::is_on(crate::settings::Key::GITHUB);
        self.off_task(
            client,
            move || {
                let mut dirs = dirs;
                dirs.extend(pids.iter().filter_map(|p| crate::mux::procinfo::cwd_of(*p)));
                offer::read(&offer::Ask {
                    dirs,
                    others,
                    github,
                })
            },
            move |ctx, client, found| {
                let Some(found) = found else {
                    return;
                };
                let asked = Asked {
                    question,
                    programs,
                    found,
                    closed,
                    near,
                };
                ctx.ask_close_offered(client, tab, asked);
            },
        );
    }

    /// The offer put in the plain question's place, while that question is
    /// still the box on top, unanswered.
    pub(crate) fn open_close_question(&mut self, client: ClientId, tab: TabId, asked: Asked) {
        let Asked {
            question,
            programs,
            found,
            closed,
            near,
        } = asked;
        let unanswered = closed.lock().unwrap_or_else(|e| e.into_inner()).is_some();
        let Some(c) = self.clients.get_mut(&client) else {
            return;
        };
        let on_top = c.overlays.layers.last().is_some_and(|l| {
            l.overlay.kind() == PLAIN
                && l.overlay
                    .as_any()
                    .downcast_ref::<Confirm>()
                    .is_some_and(Confirm::untouched)
        });
        if !unanswered || !on_top || !self.tabs.contains_key(&tab) {
            return;
        }
        let mut under = Vec::new();
        if !programs.is_empty() {
            under.push(("Running: ".to_string(), programs.join(", ")));
        }
        under.extend(found.lines());
        let mut menu: Box<dyn crate::ui::Overlay> = Box::new(
            Menu::new(
                question,
                vec![
                    MenuOption::new("Close the tab"),
                    MenuOption::new("Close and remove the worktree"),
                    MenuOption::new("Cancel"),
                ],
            )
            .under(under)
            .strict(),
        );
        if let Some(at) = near {
            menu.open_near(at);
        }
        let then: Then = Box::new(move |server, client, outcome| {
            let taken = closed.lock().unwrap_or_else(|e| e.into_inner()).take();
            let Some(closed) = taken else {
                return;
            };
            match outcome {
                Outcome::Chose(CLOSE) => {
                    server.close_as_asked(client, tab, closed);
                }
                Outcome::Chose(REMOVE) => {
                    let pids = server.pids_of(tab);
                    if server.close_as_asked(client, tab, closed) {
                        server.remove_offered(client, found, pids);
                    }
                }
                _ => {}
            }
        });
        // In the plain question's place, keeping where it came from, so Esc
        // still goes back to the palette or menu that asked.
        let Some(layer) = self
            .clients
            .get_mut(&client)
            .and_then(|c| c.overlays.layers.last_mut())
        else {
            return;
        };
        layer.overlay = menu;
        layer.then = Some(then);
        self.overlays_changed(client);
    }

    /// The tab closed as its question's yes closes it; whether it was
    /// still open to close.
    fn close_as_asked(&mut self, client: ClientId, tab: TabId, closed: Closed) -> bool {
        if !self.tabs.contains_key(&tab) {
            return false;
        }
        match closed {
            Closed::Key(then) => {
                self.kill_tab(tab);
                then(self);
            }
            Closed::Mission(name) => {
                let (_, let_go) = self.kill_tabs_saying(&[tab]);
                self.mission_note(client, format!("Closed tab {name}.{let_go}"));
            }
        }
        true
    }

    /// The directories `tab`'s panes have open (where each pane's Claude
    /// says it works, its own shell's, its cwd, and the tab's `@tab_dir`),
    /// the processes whose directories are read off the task, and the
    /// directories every other pane has open.
    fn dirs_of(&self, tab: TabId) -> (Vec<PathBuf>, Vec<u32>, Vec<PathBuf>) {
        let mine = self.panes_with_parked(tab);
        let dirs_of_pane = |p: PaneId| -> Vec<PathBuf> {
            [
                self.pane_dir_as_said(p),
                self.pane_own_dir_as_said(p),
                self.panes.get(&p).and_then(|s| s.pane.cwd()),
            ]
            .into_iter()
            .flatten()
            .collect()
        };
        let mut dirs: Vec<PathBuf> = mine.iter().flat_map(|p| dirs_of_pane(*p)).collect();
        dirs.extend(self.tab_path(tab).map(PathBuf::from));
        let pids = mine
            .iter()
            .filter_map(|p| self.panes.get(p)?.pane.pid())
            .collect();
        let others = self
            .panes
            .keys()
            .filter(|p| !mine.contains(p))
            .flat_map(|p| dirs_of_pane(*p))
            .chain(
                self.tabs
                    .keys()
                    .filter(|t| **t != tab)
                    .filter_map(|t| self.tab_path(*t).map(PathBuf::from)),
            )
            .collect();
        (dirs, pids, others)
    }

    /// The processes `tab`'s panes run (their own and the group in front),
    /// read before they are ended.
    fn pids_of(&self, tab: TabId) -> Vec<u32> {
        self.panes_with_parked(tab)
            .iter()
            .filter_map(|p| self.panes.get(p))
            .flat_map(|s| [s.pane.pid(), s.pane.foreground_pgid()])
            .flatten()
            .collect()
    }

    /// The offered worktree removed once `pids` have ended and nothing the
    /// question was built from has changed; what happened said.
    fn remove_offered(&mut self, client: ClientId, found: Offer, pids: Vec<u32>) {
        // Done though the client has gone, its words then for whoever is there.
        let answers = self.answers(client);
        let say = move |ctx: &mut dyn Ctx, text: String| {
            let client = ctx.clients().contains_key(&client).then_some(client);
            answers.send(Event::to::<Ui>(UiEvent::Said { client, text }));
        };
        self.in_background(
            move || ended(&pids, ENDING),
            move |ctx, ended| {
                let name = found.name();
                if !ended {
                    let text = format!("Kept the worktree {name}: its tab's programs hadn't ended");
                    say(ctx, text);
                    return;
                }
                let open = crate::worktree_sweep::serve::Sweep::open(ctx);
                ctx.in_background(
                    move || match offer::changed(&found, &open) {
                        Some(why) => Err(format!("Kept the worktree {name}: {why}")),
                        None => offer::remove(&found)
                            .map(|()| format!("Removed the worktree {name}, kept its branch"))
                            .map_err(|e| format!("Couldn't remove the worktree {name}: {e}")),
                    },
                    move |ctx, said| {
                        say(ctx, said.unwrap_or_else(|e| e));
                        ctx.mission_worktrees_removed();
                    },
                );
            },
        );
    }
}

/// Whether `dir` is under a `.claude/worktrees` folder, read from the
/// path alone, so a tab in no worktree is never read off the task.
fn under_worktrees(dir: &std::path::Path) -> bool {
    let parts: Vec<_> = dir.components().map(|c| c.as_os_str()).collect();
    parts
        .windows(2)
        .any(|w| w[0] == ".claude" && w[1] == "worktrees")
}

/// Whether every one of `pids` has ended within `wait`.
fn ended(pids: &[u32], wait: Duration) -> bool {
    let deadline = Instant::now() + wait;
    loop {
        // Signal 0 only asks whether the process is still there.
        let alive = pids
            .iter()
            .any(|p| unsafe { libc::kill(*p as libc::pid_t, 0) } == 0);
        if !alive {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

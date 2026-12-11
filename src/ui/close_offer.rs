//! A tab's close question, offering to remove the worktree it was in when
//! that worktree's work hasn't landed (src/worktree_sweep/offer.rs, boards
//! 222 and 223): the prefix's `&`, the palette's close, `M-w` with "Ask
//! before closing a pane" on, and mission control's "Close the tab" all ask
//! here. With Settings' `close_tab_offers_worktree_removal` on (and not in
//! `switchboard try`'s server), what the offer needs is read off the
//! server's task first, then the question opens: **Close the tab**
//! (chosen as it opens), **Close and remove the worktree** and **Cancel**,
//! the programs running in its panes, the worktree's path and what removing
//! it would lose listed under them; with nothing to offer, the plain
//! question, as before.
//!
//! Removing waits, off the task, for every pane the tab closed (parked ones
//! included) to end its program, reads again what the question was built
//! from (`offer::changed`) against the panes as they are then, and removes
//! the worktree only when nothing differs, saying through `say` what was
//! removed or why it was kept.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use crate::mux::part::CtxExt;
use crate::mux::server::{ClientId, Server};
use crate::mux::{PaneId, TabId};
use crate::ui::{Confirm, Menu, MenuOption, Outcome, Then};
use crate::worktree_sweep::offer::{self, Offer};

/// What happens once a yes has closed the tab.
pub enum Closed {
    /// A key's close: the tab killed, then this.
    Key(Box<dyn FnOnce(&mut Server) + Send>),
    /// Mission control's "Close the tab": its note says what closed.
    Mission(String),
}

/// A close question, read and ready to open.
pub struct Asked {
    question: String,
    programs: Vec<String>,
    /// The worktree it offers to remove, when it offers one.
    found: Option<Offer>,
    closed: Closed,
    /// Where the click that asked was, so the question opens beside it
    /// once what it offers is read.
    near: Option<(u16, u16)>,
}

/// How long the programs of a closed tab's panes have to end before the
/// worktree is kept rather than removed under them.
const ENDING: Duration = Duration::from_secs(10);

/// The options, in their order.
const CLOSE: usize = 0;
const REMOVE: usize = 1;

impl Server {
    /// The close question for `tab`, offering to remove its worktree when
    /// it has one to offer.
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
        if !crate::worktree_sweep::serve::offers() || tokio::runtime::Handle::try_current().is_err()
        {
            let asked = Asked {
                question,
                programs,
                found: None,
                closed,
                near: None,
            };
            self.open_close_question(client, tab, asked);
            return;
        }
        let (dirs, pids, others) = self.dirs_of(tab);
        let near = self.clients.get(&client).and_then(|c| c.pressed_at);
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

    /// The close question opened, offering to remove the worktree when
    /// `asked` found one, else asked plainly.
    pub(crate) fn open_close_question(&mut self, client: ClientId, tab: TabId, asked: Asked) {
        let Asked {
            question,
            programs,
            found,
            closed,
            near,
        } = asked;
        let placed = |mut overlay: Box<dyn crate::ui::Overlay>| {
            if let Some(at) = near {
                overlay.open_near(at);
            }
            overlay
        };
        let Some(found) = found else {
            let then: Then = Box::new(move |server, client, outcome| {
                if outcome == Outcome::Yes {
                    server.close_as_asked(client, tab, closed);
                }
            });
            let question = placed(Box::new(Confirm::new(question).list(programs)));
            self.open(client, question, Some(then));
            return;
        };
        let mut under = Vec::new();
        if !programs.is_empty() {
            under.push(("Running: ".to_string(), programs.join(", ")));
        }
        under.extend(found.lines());
        let menu = Menu::new(
            question,
            vec![
                MenuOption::new("Close the tab"),
                MenuOption::new("Close and remove the worktree"),
                MenuOption::new("Cancel"),
            ],
        )
        .under(under);
        let then: Then = Box::new(move |server, client, outcome| match outcome {
            Outcome::Chose(CLOSE) => {
                server.close_as_asked(client, tab, closed);
            }
            Outcome::Chose(REMOVE) => {
                let pids = server.pids_of(tab);
                if server.close_as_asked(client, tab, closed) {
                    server.remove_offered(found, pids);
                }
            }
            _ => {}
        });
        self.open(client, placed(Box::new(menu)), Some(then));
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
    fn remove_offered(&mut self, found: Offer, pids: Vec<u32>) {
        self.in_background(
            move || ended(&pids, ENDING),
            move |ctx, ended| {
                let name = found.name();
                if !ended {
                    ctx.say(
                        None,
                        &format!("Kept the worktree {name}: its tab's programs hadn't ended"),
                    );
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
                    |ctx, said| {
                        let words = said.unwrap_or_else(|e| e);
                        ctx.say(None, &words);
                        ctx.mission_worktrees_removed();
                    },
                );
            },
        );
    }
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

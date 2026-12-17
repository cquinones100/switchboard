//! A tab moved to another number, and pinned to it: M-p's "Move this tab
//! to number…" (a picker of the open tabs' numbers and the next free one),
//! "Pin this tab's number" and "Unpin this tab's number", and `switchboard
//! tab-number`. Moving onto another tab's number swaps the two; a pin is the
//! tab's own option (`pins::OPTION`), so it goes with the tab, never stays
//! with the number. While a pinned tab is closed, the server keeps its
//! number from new tabs (`Server::closed_pins`, src/tabs/pins.rs) until it
//! is reopened, unpinned, removed from the Reopen view or gone from its log.

use std::path::Path;

use super::pins::{self, Pin};
use crate::mux::TabId;
use crate::mux::keys::Action;
use crate::mux::server::{ClientId, Reply, Server, TAB_NUMBER};
use crate::paths;
use crate::ui::menu::{Menu, MenuOption};

impl Server {
    /// The numbers closed pinned tabs hold, which no new tab takes.
    pub(crate) fn closed_pin_numbers(&mut self) -> Vec<usize> {
        self.closed_pins.numbers(&paths::state_dir())
    }

    /// The smallest number no open tab has and no closed tab is pinned to:
    /// the one the next new tab takes.
    pub fn next_free_number(&mut self) -> usize {
        let held = self.closed_pin_numbers();
        (1..)
            .find(|n| self.tab_numbered(*n).is_none() && !held.contains(n))
            .unwrap_or(1)
    }

    /// Whether a tab's number is pinned.
    pub fn number_pinned(&self, tab: TabId) -> bool {
        self.tabs
            .get(&tab)
            .is_some_and(|t| pins::is_pinned(&t.opts))
    }

    /// `tab` moved to number `n`: swapped with the open tab there, else
    /// moved to it when no closed pinned tab holds it. Gives what to say.
    pub fn move_tab_to_number(&mut self, tab: TabId, n: usize) -> Result<String, String> {
        if !self.tabs.contains_key(&tab) || self.is_notices_tab(tab) {
            return Err("That tab has closed.".into());
        }
        if n == 0 {
            return Err("Tab numbers start at 1.".into());
        }
        let from = self.tab_number(tab);
        if from == n {
            return Ok(format!("This tab is tab {n} already."));
        }
        let other = self.tab_numbered(n).filter(|t| *t != tab);
        if other.is_none()
            && let Some(pin) = self.closed_pins.holding(&paths::state_dir(), n)
        {
            return Err(format!(
                "Tab {n} is kept for {}, a closed pinned tab: reopen it from Reopen, or free its number with switchboard tab-number --unpin {n}.",
                if pin.name.is_empty() {
                    "a tab"
                } else {
                    &pin.name
                }
            ));
        }
        self.set_number(tab, n);
        let said = match other {
            Some(o) => {
                self.set_number(o, from);
                format!("Tab {from} is now tab {n}; tab {n} is now tab {from}")
            }
            None => format!("Tab {from} is now tab {n}"),
        };
        self.redraw_everywhere();
        Ok(said)
    }

    fn set_number(&mut self, tab: TabId, n: usize) {
        if let Some(t) = self.tabs.get_mut(&tab) {
            t.opts.insert(TAB_NUMBER.into(), n.to_string());
        }
    }

    /// A tab's number pinned or unpinned. Gives what to say.
    pub fn pin_tab_number(&mut self, tab: TabId, pin: bool) -> Result<String, String> {
        let n = self.tab_number(tab);
        let Some(t) = self.tabs.get_mut(&tab).filter(|_| n > 0) else {
            return Err("That tab has closed.".into());
        };
        let was = pins::is_pinned(&t.opts);
        if pin {
            t.opts.insert(pins::OPTION.into(), "1".into());
        } else {
            t.opts.remove(pins::OPTION);
        }
        self.redraw_everywhere();
        Ok(match (pin, was) {
            (true, true) => format!("Tab {n} is pinned already"),
            (true, false) => format!("Tab {n} is pinned"),
            (false, true) => format!("Tab {n} is no longer pinned"),
            (false, false) => format!("Tab {n} isn't pinned"),
        })
    }

    /// `--unpin <n>`: the open tab numbered `n` unpinned, else the closed
    /// pinned tab holding it, so a new tab may take it.
    pub fn unpin_number(&mut self, n: usize) -> Result<String, String> {
        if let Some(tab) = self.tab_numbered(n) {
            return self.pin_tab_number(tab, false);
        }
        match self.closed_pins.free(&paths::state_dir(), n) {
            Some(_) => Ok(format!("Tab {n} is no longer kept: a new tab may take it")),
            None => Err(format!("No tab is pinned to {n}.")),
        }
    }

    /// Every closed pinned tab.
    pub fn closed_pin_list(&mut self) -> Vec<Pin> {
        self.closed_pins.list(&paths::state_dir())
    }

    /// The closed tabs pinned to these numbers let go, as their rows have
    /// left the Reopen view.
    pub fn let_go_pins(&mut self, numbers: Vec<usize>) {
        for n in numbers {
            self.closed_pins.free(&paths::state_dir(), n);
        }
    }

    /// The pin of a pinned tab closing, kept with its number.
    pub fn keep_closed_pin(&mut self, pin: Pin) {
        self.closed_pins.keep(&paths::state_dir(), pin);
    }

    /// A tab reopened from the Reopen view: given back the number it was
    /// pinned to, matched by its Claude session, else its name and
    /// directory, and pinned again.
    pub fn give_pin_back(
        &mut self,
        tab: TabId,
        closed: Option<i64>,
        session: Option<&str>,
        name: &str,
        path: Option<&Path>,
    ) {
        let Some(pin) = self
            .closed_pins
            .take(&paths::state_dir(), closed, session, name, path)
        else {
            return;
        };
        let held = self.tab_numbered(pin.number).filter(|t| *t != tab);
        if let Some(t) = self.tabs.get_mut(&tab) {
            if held.is_none() {
                t.opts.insert(TAB_NUMBER.into(), pin.number.to_string());
            }
            t.opts.insert(pins::OPTION.into(), "1".into());
        }
        self.redraw_everywhere();
    }

    /// A closed tab removed from the Reopen view: its pin, if it had one,
    /// let go, its number free again.
    pub fn drop_closed_pin(
        &mut self,
        closed: Option<i64>,
        session: Option<&str>,
        name: &str,
        path: Option<&Path>,
    ) {
        self.closed_pins
            .take(&paths::state_dir(), closed, session, name, path);
    }

    /// M-p's "Move this tab to number…": each other open tab's number and
    /// name, in order, then the next free number; ↑↓ and Enter or a click.
    pub fn tab_number_menu(&mut self, client: ClientId, tab: TabId) {
        let from = self.tab_number(tab);
        if from == 0 {
            return;
        }
        let mut others: Vec<(usize, TabId)> = self
            .sessions
            .iter()
            .flat_map(|s| s.tabs.iter().copied())
            .filter(|t| *t != tab && !self.is_notices_tab(*t))
            .map(|t| (self.tab_number(t), t))
            .collect();
        others.sort_unstable();
        let mut numbers: Vec<usize> = Vec::new();
        let mut options: Vec<MenuOption> = Vec::new();
        for (n, t) in others {
            let pinned = if self.number_pinned(t) { "pinned" } else { "" };
            options.push(MenuOption::new(format!("{n} {}", self.tab_label(t))).aside(pinned));
            numbers.push(n);
        }
        let free = self.next_free_number();
        options.push(MenuOption::new(format!("{free} (free)")));
        numbers.push(free);
        let menu = Menu::new(format!("Move tab {from} to…"), options).foot(
            "",
            "Another tab's number swaps the two tabs' numbers; a pin stays with its tab.",
        );
        self.choose(client, menu, move |server, client, chose| {
            let Some(n) = chose.and_then(|i| numbers.get(i).copied()) else {
                return;
            };
            let said = server.move_tab_to_number(tab, n).unwrap_or_else(|e| e);
            server.say(Some(client), &said);
        });
    }

    /// The one of "Pin this tab's number" and "Unpin this tab's number"
    /// the palette leaves out, as the client's tab is pinned or not.
    pub fn pin_not_offered(&self, client: ClientId) -> Action {
        let pinned = self
            .current_pane(client)
            .and_then(|p| self.pane_tab(p))
            .is_some_and(|tab| self.number_pinned(tab));
        if pinned {
            Action::PinTabNumber
        } else {
            Action::UnpinTabNumber
        }
    }

    /// `switchboard tab-number [-t tab] <n> | --pin | --unpin [<n>]`:
    /// `long` its `--` options, `rest` what follows its `-t`, `tab`
    /// the tab `-t` or the caller names. Says what it did, as M-p's
    /// commands do, and gives it back.
    pub fn tab_number_command(
        &mut self,
        long: &[String],
        rest: &[String],
        targeted: bool,
        tab: Result<TabId, String>,
    ) -> Result<Reply, String> {
        if let Some(odd) = long.iter().find(|a| *a != "--pin" && *a != "--unpin") {
            return Err(format!("tab-number: unknown option {odd}"));
        }
        let pin = long.iter().any(|a| a == "--pin");
        let unpin = long.iter().any(|a| a == "--unpin");
        let number = match rest {
            [] => None,
            [n] => Some(
                n.parse::<usize>()
                    .ok()
                    .filter(|n| *n > 0)
                    .ok_or_else(|| format!("tab-number: not a tab number: {n}"))?,
            ),
            _ => return Err("tab-number takes one number".into()),
        };
        let said = match (pin, unpin, number) {
            (true, true, _) => return Err("tab-number: --pin or --unpin, not both".into()),
            (false, true, Some(n)) if !targeted => self.unpin_number(n)?,
            (true, false, None) | (false, true, None) => self.pin_tab_number(tab?, pin)?,
            (false, false, Some(n)) => self.move_tab_to_number(tab?, n)?,
            (false, false, None) => return Err("tab-number: which number?".into()),
            _ => return Err("tab-number: --pin and --unpin take no number with -t".into()),
        };
        self.say(None, &said);
        Ok(Reply::ok(format!("{said}\n")))
    }

    /// M-p's "Pin this tab's number" and "Unpin this tab's number".
    pub fn pin_tab_number_asked(&mut self, client: ClientId, tab: TabId, pin: bool) {
        let said = self.pin_tab_number(tab, pin).unwrap_or_else(|e| e);
        self.say(Some(client), &said);
    }
}

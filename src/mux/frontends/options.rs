//! The options of mission control's menus, an item's and a view's, as
//! offers: mission control's own menus (`Server::item_options_away`), so
//! every option is under the view it came from, but for one that opens a
//! box of mission control's or needs its screen (src/remote/views.rs says
//! which).
//!
//! An option is named by what it does (`NAMES`), never by its words, with a
//! need for what tells two of one name in a menu apart (which link, which
//! tab), and found again by them in the menu as it stands when it is run, so
//! one no longer offered is refused. One mission control asks about, or that
//! starts work in a tab, comes back with its question.

use switchboard_protocol as wire;
use switchboard_protocol::action::{Choice, Done, Go, Offer, Outcome, Target, names};
use switchboard_protocol::frontend::Run;

use super::ConnectionId;
use super::asks::YesOrNo;
use super::limits::Audience;
use crate::autopilot::Act;
use crate::mission::Ran;
use crate::mission::choices::Do;
use crate::mission::slack_board;
use crate::mission::view_acts::Whole;
use crate::mission::views::View;
use crate::mission::{NoticeLook, views as mission_views};
use crate::mux::server::Server;
use crate::mux::{PaneId, TabId};
use crate::remote::options::{GONE, Offered, ViewOption};
use crate::remote::views::{self, Kind};
use crate::settings::{self, Key};
use crate::work::tab::Work;

/// Every name an option may have, for `Welcome::options`: what it does,
/// whatever its words in mission control's menus.
const NAMES: [&str; 18] = [
    GO_TO_TAB,
    OPEN_LINK,
    COPY,
    "move-in-merge-queue",
    "leave-merge-queue",
    "go-on-anyway",
    "dismiss",
    "dismiss-all",
    "skip",
    "unskip",
    "unskip-all",
    "set-priority",
    "type-into-tab",
    "start-work",
    "shape",
    "refresh",
    names::PAUSE_AUTOPILOT,
    names::RESUME_AUTOPILOT,
];

const GO_TO_TAB: &str = "go-to-tab";
const OPEN_LINK: &str = "open-link";
const COPY: &str = "copy";

pub(super) fn is_an_option(action: &str) -> bool {
    NAMES.contains(&action)
}

/// The options an audience may run, by name.
pub(super) fn names_for(audience: Audience) -> Vec<String> {
    let has_views = audience == Audience::Full || settings::is_on(Key::PHONE_VIEWS);
    let all = NAMES.iter().filter(|_| has_views);
    all.map(|name| name.to_string()).collect()
}

/// An option's name, and what tells it from another of that name in the same
/// menu, by the need it is given as.
#[derive(Debug, PartialEq)]
struct Named {
    name: &'static str,
    apart: Vec<(&'static str, String)>,
}

fn named(name: &'static str) -> Named {
    let apart = Vec::new();
    Named { name, apart }
}

fn apart(name: &'static str, need: &'static str, value: impl ToString) -> Named {
    let apart = vec![(need, value.to_string())];
    Named { name, apart }
}

/// What an option of an item's menu does, by name: `tab_of` gives the tab a
/// pane going to a tab goes to is in. `None` for one no name covers, which
/// isn't offered.
fn name_of(
    item: Option<&crate::items::Item>,
    kind: &Kind,
    act: &Do,
    tab_of: &dyn Fn(&str) -> Option<TabId>,
) -> Option<Named> {
    match kind {
        Kind::Go(pane) => return Some(apart(GO_TO_TAB, "tab", tab_of(pane)?.0)),
        Kind::Open(url) => return Some(apart(OPEN_LINK, "link", url)),
        Kind::Copy(text) => return Some(apart(COPY, "text", text)),
        Kind::Run(_) => {}
    }
    Some(match act {
        Do::PrMove { way, .. } => apart("move-in-merge-queue", "way", way),
        Do::PrLeave { .. } => named("leave-merge-queue"),
        Do::GoOnAnyway { .. } => named("go-on-anyway"),
        Do::Dismiss { .. } => named("dismiss"),
        Do::DismissAll(_) => named("dismiss-all"),
        // A message's own, its thread's with it, or every one shown.
        Do::SlackDismiss(messages) => {
            let own = item.map_or(0, |item| slack_board::members(item).len().max(1));
            named(if messages.len() > own {
                "dismiss-all"
            } else {
                "dismiss"
            })
        }
        Do::Autopilot(Act::Skip(_)) => named("skip"),
        Do::Autopilot(Act::Unskip(Some(_))) => named("unskip"),
        Do::Autopilot(Act::Unskip(None)) => named("unskip-all"),
        Do::Autopilot(Act::Priority(_, to)) => apart("set-priority", "priority", to),
        Do::TypeInto { tab, text, .. } => Named {
            name: "type-into-tab",
            apart: vec![("tab", tab.0.to_string()), ("words", text.clone())],
        },
        Do::StartIn { dir, work } => {
            let name = match work {
                Work::Shape(_) => "shape",
                _ => "start-work",
            };
            apart(name, "place", dir.to_string_lossy())
        }
        _ => return None,
    })
}

/// A menu's option as it is offered: an offer each, in the menu's order and
/// its words, two of one name told apart by the one choice each has for a
/// need.
fn offer_of(option: &Offered, named: &Named) -> Offer {
    let choices = named.apart.iter().map(|(need, value)| {
        let choice = Choice {
            value: value.clone(),
            words: option.label.clone(),
            detail: String::new(),
            group: None,
        };
        (need.to_string(), vec![choice])
    });
    Offer {
        action: named.name.to_string(),
        words: option.label.clone(),
        allowed: true,
        why_not: None,
        asks: matches!(option.kind, Kind::Run(Some(_))),
        choices: choices.collect(),
    }
}

/// Which of a menu's options a run means: the one of its name, and of what is
/// given where that tells it from the others.
fn meant(options: &[&Named], run: &Run) -> Result<usize, String> {
    let fits = |i: &usize| {
        let option = options[*i];
        let is_given = |(need, value): &(&str, String)| {
            let given = run.given.get(*need).and_then(|g| g.first());
            given.is_none_or(|given| given == value)
        };
        option.name == run.action && option.apart.iter().all(is_given)
    };
    let fitting: Vec<usize> = (0..options.len()).filter(fits).collect();
    let first = *fitting.first().ok_or(GONE)?;
    let differs =
        |need: &&(&str, String)| !fitting.iter().all(|i| options[*i].apart.contains(need));
    match options[first].apart.iter().find(differs) {
        Some((need, _)) => Err(format!("It needs {need}: there are several.")),
        None => Ok(first),
    }
}

/// An option of a menu, with its name and what it runs.
struct Listed {
    offered: Offered,
    named: Named,
    runs: Runs,
}

enum Runs {
    Item(Box<crate::items::Item>, Do),
    View(ViewOption),
}

impl Server {
    /// The views an audience is sent, as mission control shows them now.
    pub(super) fn views_for(&mut self, audience: Audience) -> Vec<View> {
        if audience == Audience::Phone {
            return self.views_away().unwrap_or_default();
        }
        let look = NoticeLook::every(views::SCREENFUL);
        self.mission_views(false, &[crate::autopilot::mission_view::ID], &look)
    }

    /// The pane going to a tab goes to: for the phone its Claude's, the one
    /// it has a channel for, and for the rest the tab's own.
    pub(super) fn goes_to(
        &self,
        audience: Audience,
    ) -> Box<dyn Fn(TabId) -> Option<String> + 'static> {
        if audience == Audience::Phone {
            return Box::new(self.claude_panes_of_tabs());
        }
        let active: std::collections::HashMap<TabId, String> = self
            .tabs
            .iter()
            .map(|(id, tab)| (*id, tab.active.to_string()))
            .collect();
        Box::new(move |tab| active.get(&tab).cloned())
    }

    pub(super) fn item_offers(
        &self,
        view: &View,
        item: &crate::items::Item,
        goes_to: &dyn Fn(TabId) -> Option<String>,
    ) -> Vec<Offer> {
        let options = self.item_options_named(view, item, goes_to);
        let options = options.iter();
        options.map(|o| offer_of(&o.offered, &o.named)).collect()
    }

    pub(super) fn view_offers(&self, view: &View) -> Vec<Offer> {
        let options = self.view_options_named(view);
        let options = options.iter();
        options.map(|o| offer_of(&o.offered, &o.named)).collect()
    }

    fn item_options_named(
        &self,
        view: &View,
        item: &crate::items::Item,
        goes_to: &dyn Fn(TabId) -> Option<String>,
    ) -> Vec<Listed> {
        // Nothing on the usage board acts.
        if view.id == crate::usage::usage_view::ID {
            return Vec::new();
        }
        let tab_of = |pane: &str| {
            let pane = pane.parse::<PaneId>().ok()?;
            Some(self.panes.get(&pane)?.tab)
        };
        let options = self.item_options_away(view, item, goes_to).into_iter();
        options
            .filter_map(|(offered, act)| {
                Some(Listed {
                    named: name_of(Some(item), &offered.kind, &act, &tab_of)?,
                    offered,
                    runs: Runs::Item(Box::new(item.clone()), act),
                })
            })
            .collect()
    }

    fn view_options_named(&self, view: &View) -> Vec<Listed> {
        if view.id == crate::usage::usage_view::ID {
            return Vec::new();
        }
        let options = self.view_options_away(view).into_iter();
        options
            .filter_map(|(offered, act)| {
                let named = match &act {
                    ViewOption::Pause(true) => named(names::PAUSE_AUTOPILOT),
                    ViewOption::Pause(false) => named(names::RESUME_AUTOPILOT),
                    ViewOption::Whole(Whole::Refresh(_)) => named("refresh"),
                    ViewOption::Whole(Whole::Do(act)) => {
                        name_of(None, &offered.kind, act, &|_| None)?
                    }
                    ViewOption::Whole(_) => return None,
                };
                Some(Listed {
                    offered,
                    named,
                    runs: Runs::View(act),
                })
            })
            .collect()
    }

    /// What can be done to a view or an item, asked for by itself.
    pub(super) fn menu_offers(
        &mut self,
        audience: Audience,
        on: &Target,
    ) -> Result<Vec<Offer>, String> {
        let (view, item) = self.menu_of(audience, on)?;
        let goes_to = self.goes_to(audience);
        Ok(match item {
            Some(item) => self.item_offers(&view, &item, &goes_to),
            None => self.view_offers(&view),
        })
    }

    fn menu_of(
        &mut self,
        audience: Audience,
        on: &Target,
    ) -> Result<(View, Option<crate::items::Item>), String> {
        let (key, id) = match on {
            Target::View { view } => (view, None),
            Target::Item { view, item } => (view, Some(item)),
            _ => return Err("That is an option of a view or of its items.".into()),
        };
        if audience == Audience::Phone && !settings::is_on(Key::PHONE_VIEWS) {
            return Err("Mission control on the phone is off.".into());
        }
        let views = self.views_for(audience);
        let view = views.into_iter().find(|v| v.key() == key.0).ok_or(GONE)?;
        let Some(id) = id else {
            return Ok((view, None));
        };
        let mut items = view.data.items.iter();
        let item = items
            .find(|i| i.id == id.0 && !mission_views::is_header(i))
            .cloned()
            .ok_or(GONE)?;
        Ok((view, Some(item)))
    }

    /// An option run: `answered` once its question has had a yes.
    pub(super) fn option_run(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        run: &Run,
        answered: bool,
    ) -> Result<Option<Outcome>, String> {
        let (view, item) = self.menu_of(audience, &run.on)?;
        let mut options = match &item {
            Some(item) => self.item_options_named(&view, item, &self.goes_to(audience)),
            None => self.view_options_named(&view),
        };
        let at = meant(&options.iter().map(|o| &o.named).collect::<Vec<_>>(), run)?;
        let Listed { offered, runs, .. } = options.swap_remove(at);
        let done = match &offered.kind {
            Kind::Run(Some(question)) if !answered => {
                return Ok(Some(self.frontend_asks(
                    to,
                    run,
                    YesOrNo::plain(question.clone()),
                )));
            }
            Kind::Run(_) => None,
            Kind::Open(url) => Some(Done {
                open: Some(url.clone()),
                ..Done::default()
            }),
            Kind::Copy(text) => Some(Done {
                copy: Some(text.clone()),
                ..Done::default()
            }),
            Kind::Go(pane) => {
                let pane = pane.parse::<PaneId>().map_err(|()| GONE)?;
                Some(Done {
                    go: Some(Go::Pane {
                        pane: wire::PaneId(pane.0),
                    }),
                    ..Done::default()
                })
            }
        };
        eprintln!(
            "switchboard server: from your {}: {}: {}",
            audience.name(),
            view.key(),
            offered.label
        );
        let ran = match runs {
            Runs::Item(item, act) => self.item_option_run(&view, &item, &offered, act)?,
            Runs::View(act) if done.is_none() => self.view_option_run(act)?,
            Runs::View(_) => Ran::Said(String::new()),
        };
        // Done by the frontend itself.
        if let Some(done) = done {
            return Ok(Some(Outcome::Done(done)));
        }
        let reply = self.frontend_finishes(to, run.request.clone(), |said| Done {
            say: Some(said),
            ..Done::default()
        });
        self.answer_ran(ran, reply);
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(label: &str, kind: Kind) -> Offered {
        Offered {
            label: label.into(),
            kind,
        }
    }

    fn run(action: &str, given: &[(&str, &str)]) -> Run {
        let given = given.iter();
        Run {
            request: wire::RequestId(1),
            action: action.into(),
            on: Target::Nothing,
            given: given
                .map(|(need, value)| (need.to_string(), vec![value.to_string()]))
                .collect(),
        }
    }

    #[test]
    fn an_option_is_named_by_what_it_does_whatever_its_words() {
        let no_tab = |_: &str| None;
        let named_as = |kind: &Kind, act: &Do| name_of(None, kind, act, &no_tab).unwrap();
        let link = || "https://x".to_string();
        let open = named_as(&Kind::Open(link()), &Do::Open(link()));
        assert_eq!(open, apart("open-link", "link", "https://x"));
        let leave = Do::PrLeave {
            common: "/r/.git".into(),
            number: 7,
        };
        let asked = Kind::Run(Some("Take it out?".into()));
        assert_eq!(named_as(&asked, &leave), named("leave-merge-queue"));
        let go_on = Do::GoOnAnyway {
            common: "/r/.git".into(),
            branch: "main".into(),
        };
        for named in [open, named_as(&asked, &leave), named_as(&asked, &go_on)] {
            assert!(is_an_option(named.name));
        }
        assert_eq!(name_of(None, &asked, &Do::Peek(TabId(1)), &no_tab), None);
    }

    #[test]
    fn two_options_of_one_name_are_told_apart_by_what_they_need() {
        let [a, b] = ["https://a", "https://b"].map(|url| apart(OPEN_LINK, "link", url));
        let one = named("dismiss");
        let menu = [&a, &one, &b];
        assert_eq!(meant(&menu, &run("dismiss", &[])), Ok(1));
        assert_eq!(
            meant(&menu, &run(OPEN_LINK, &[("link", "https://b")])),
            Ok(2)
        );
        let which = meant(&menu, &run(OPEN_LINK, &[]));
        assert_eq!(which, Err("It needs link: there are several.".into()));
        assert_eq!(meant(&menu[..2], &run(OPEN_LINK, &[])), Ok(0));
        let gone = meant(&menu, &run(OPEN_LINK, &[("link", "https://c")]));
        assert_eq!(gone, Err(GONE.into()));
        assert_eq!(meant(&menu, &run("refresh", &[])), Err(GONE.into()));
    }

    #[test]
    fn an_option_mission_control_asks_about_says_so() {
        let resume = option(views::RESUME, views::pause_kind(false));
        assert!(offer_of(&resume, &named(names::RESUME_AUTOPILOT)).asks);
        let pause = option(views::PAUSE, views::pause_kind(true));
        assert!(!offer_of(&pause, &named(names::PAUSE_AUTOPILOT)).asks);
    }
}

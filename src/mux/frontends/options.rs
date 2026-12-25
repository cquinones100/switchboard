//! The options of mission control's menus, an item's and a view's, as
//! offers. What the phone can do with one is src/remote/views.rs's to say
//! (`kind_of`); one that opens something in the workspace, or asks there, is
//! the macOS app's besides (`NAMES_IN_THE_APP`), run by its own client as a
//! terminal's mission control runs it. One that changes only what mission
//! control's own screen shows is offered to none.
//!
//! An option is named by what it does (`NAMES`), never by its words, with a
//! need for what tells two of one name in a menu apart (which link, which
//! tab), and found again by them in the menu as it stands when it is run, so
//! one no longer offered is refused. One mission control asks about, or that
//! starts work in a tab, comes back with its question.

use std::borrow::Cow;

use switchboard_protocol as wire;
use switchboard_protocol::action::{Choice, Done, Go, Offer, Outcome, Target, names};
use switchboard_protocol::frontend::Run;

use super::ConnectionId;
use super::asks::YesOrNo;
use super::limits::Audience;
use super::views::value_text;
use crate::autopilot::Act;
use crate::day::calendar_view;
use crate::day::slack_view;
use crate::mission::Ran;
use crate::mission::choices::{self, Do, MenuFacts};
use crate::mission::mission_view::{self, MissionView};
use crate::mission::slack_board;
use crate::mission::view_acts::{self, Whole};
use crate::mission::views::View;
use crate::mission::{NoticeLook, views as mission_views};
use crate::mux::server::{ClientId, Server};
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

/// Those only a client of the server's own can finish, so offered to a
/// frontend on the computer while the macOS app draws the views: what they
/// open is over its workspace, and what they ask is asked as an action's
/// question where nothing opens (`in_place`).
const NAMES_IN_THE_APP: [&str; 60] = [
    "reopen",
    "resume-session",
    "open-tab-here",
    "forget-closed",
    "remove-worktree",
    "remove-worktrees",
    "open-note",
    "answer-invitation",
    "mark-read",
    "end-process",
    "stop-command",
    "complete-reminder",
    "close-ticket",
    "answer-suggestion",
    "reply",
    "read-beside",
    "read-log",
    "open-diff",
    "open-lazygit",
    "show-in-view",
    "open-view",
    "send-to-tab",
    "paste-into-tab",
    "ask-which-tab",
    "new-tab-for",
    "message-claude",
    "answer-with",
    "edit-file",
    "press-key",
    "restart",
    "act-on-item",
    "act-on-view",
    "ask-plugin-again",
    "check-slack",
    "check-connector",
    "mark-slack-read",
    "shape-ticket",
    "close-merged",
    "open-autopilot",
    "show-tab-title",
    "show-another-pr",
    "open-palette",
    "rename-tab",
    "default-width",
    "choose-ticket",
    "set-tab-status",
    "wait-on-tab",
    "stop-waiting-on-tab",
    "toggle-landing",
    PLAY,
    "change-setting",
    "choose-setting",
    "type-setting",
    "remind-about-tab",
    "flag-or-unflag-tab",
    "end-tab",
    super::notices::FOLD,
    super::notices::UNFOLD,
    super::notices::DISMISS_GROUP,
    super::notices::DISMISS_SHOWN,
];

/// The worktrees a question listed, as they are held with it.
const LISTED: &str = "worktrees";

const PLAY: &str = "play-media";

/// The picture or video of a Slack thread to show, where one was clicked,
/// which needs no option for it in the row's menu.
const FILE: &str = "file";

const GO_TO_TAB: &str = "go-to-tab";
const OPEN_LINK: &str = "open-link";
const COPY: &str = "copy";

pub(super) fn is_an_option(action: &str) -> bool {
    NAMES.contains(&action) || NAMES_IN_THE_APP.contains(&action)
}

/// The options an audience may run, by name.
pub(super) fn names_for(audience: Audience) -> Vec<String> {
    let has_views = audience == Audience::Full || settings::is_on(Key::PHONE_VIEWS);
    let in_the_app = NAMES_IN_THE_APP
        .iter()
        .filter(|_| audience == Audience::Full);
    let all = NAMES.iter().filter(|_| has_views).chain(in_the_app);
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

/// The same for one of `NAMES_IN_THE_APP`. What changes what mission control
/// itself shows has none (a peek, its rows folded): the app's is its own.
fn name_in_the_app(act: &Do) -> Option<Named> {
    let path = |dir: &std::path::Path| dir.to_string_lossy().into_owned();
    Some(match act {
        Do::Reopen(_) => named("reopen"),
        Do::ResumeSession(_) => named("resume-session"),
        Do::OpenHere(_) => named("open-tab-here"),
        Do::RemoveClosed(_) => named("forget-closed"),
        Do::RemoveWorktree(_) => named("remove-worktree"),
        Do::RemoveWorktrees(_) => named("remove-worktrees"),
        Do::OpenTabNote(note) | Do::OpenNote(note) => apart("open-note", "note", note),
        Do::Rsvp(_, answer) => apart("answer-invitation", "answer", answer.status()),
        Do::MarkRead(_) => named("mark-read"),
        Do::EndProcess { pid, .. } => apart("end-process", "process", pid),
        Do::StopSlot { pid, .. } => apart("stop-command", "process", pid),
        Do::SlackReminderDone { .. } => named("complete-reminder"),
        Do::CloseTicket { .. } => named("close-ticket"),
        Do::Habit { outcome, .. } => apart(
            "answer-suggestion",
            "answer",
            format!("{outcome:?}").to_lowercase(),
        ),
        // In a thread, or to the conversation itself.
        Do::SlackReply(reply) => {
            let to = reply.thread.as_deref().unwrap_or(&reply.channel);
            apart("reply", "to", to)
        }
        Do::ReadHere(url) => apart("read-beside", "link", url),
        Do::ReadLog { job, .. } => apart("read-log", "job", job),
        Do::ToolIn {
            dir,
            lazygit: false,
        } => apart("open-diff", "place", path(dir)),
        Do::ToolIn { dir, lazygit: true } => apart("open-lazygit", "place", path(dir)),
        Do::Diff(tab) => apart("open-diff", "place", tab.0),
        Do::Lazygit(tab) => apart("open-lazygit", "place", tab.0),
        Do::ShowIn { view, .. } => apart("show-in-view", "view", view.key()),
        Do::OpenView(view) => apart("open-view", "view", view),
        Do::ToTab(_) => named("send-to-tab"),
        Do::PasteToTab(_) => named("paste-into-tab"),
        Do::AskTab(_) => named("ask-which-tab"),
        Do::TabFor(_) => named("new-tab-for"),
        Do::Answer(tab) => apart("message-claude", "tab", tab.0),
        Do::AnswerWith { reply, .. } => apart("answer-with", "answer", reply),
        Do::EditFile { file, .. } => apart("edit-file", "file", file),
        Do::Press(_) => named("press-key"),
        Do::Restart => named("restart"),
        Do::CloseMerged(_) => named("close-merged"),
        Do::Autopilot(Act::ToTabs) => named("open-autopilot"),
        Do::TabTitle(_) => named("show-tab-title"),
        Do::TabPrs(_) => named("show-another-pr"),
        Do::Palette(_) => named("open-palette"),
        Do::Rename(_) => named("rename-tab"),
        Do::DefaultWidth(_) => named("default-width"),
        Do::ChooseTicket(_) => named("choose-ticket"),
        Do::TabStatus(_) => named("set-tab-status"),
        Do::WaitOn(_) => named("wait-on-tab"),
        Do::StopWaiting { on, .. } => apart("stop-waiting-on-tab", "tab", on),
        Do::LandAlone(_) => named("toggle-landing"),
        Do::SlackPlay(_) => named(PLAY),
        Do::Change(_) => named("change-setting"),
        Do::SetSetting { value, .. } => apart("choose-setting", "value", value_text(value)),
        Do::TypeSetting(_) => named("type-setting"),
        Do::Remind(_) => named("remind-about-tab"),
        Do::Pin(_) => named("flag-or-unflag-tab"),
        Do::CloseTab(_) => named("end-tab"),
        Do::View { view, act, .. } => {
            let own = mission_view::of(*view)?;
            own.acts_in_the_app(act)
                .then(|| apart("act-on-item", "act", act))?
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

/// An option of a view's own menu that the phone has too, named.
fn view_option_named(offered: Offered, act: ViewOption) -> Option<Listed> {
    let named = match &act {
        ViewOption::Pause(true) => named(names::PAUSE_AUTOPILOT),
        ViewOption::Pause(false) => named(names::RESUME_AUTOPILOT),
        ViewOption::Whole(Whole::Refresh(_)) => named("refresh"),
        ViewOption::Whole(Whole::Do(act)) => name_of(None, &offered.kind, act, &|_| None)?,
        ViewOption::Whole(_) => return None,
    };
    let runs = Runs::View(act);
    Some(Listed {
        offered,
        named,
        runs,
    })
}

fn in_the_apps_menu(label: String, named: Named, act: OfAView) -> Listed {
    let kind = Kind::Run(None);
    let offered = Offered { label, kind };
    let runs = Runs::ViewInTheApp(act);
    Listed {
        offered,
        named,
        runs,
    }
}

/// Whether an option the phone has too is run by the app's client as from a
/// terminal: starting work in a tab, which the phone asks about first and
/// opens behind, and a link of the calendar's, which opens in the browser
/// profile your calendar has.
fn runs_there(act: &Do) -> bool {
    matches!(
        act,
        Do::StartIn { .. } | Do::TypeInto { .. } | Do::OpenCalendar(_)
    )
}

/// An option of a menu, with its name and what it runs.
struct Listed {
    offered: Offered,
    named: Named,
    runs: Runs,
}

enum Runs {
    Item(Box<crate::items::Item>, Do),
    /// By the macOS app's own client.
    InTheApp(Box<crate::items::Item>, Do),
    View(ViewOption),
    /// By the macOS app's own client too.
    ViewInTheApp(OfAView),
}

/// An option of a view's own menu that the phone has no use for.
enum OfAView {
    Whole(Whole),
    Own(&'static dyn MissionView, &'static str),
    AskAgain(String),
}

impl Server {
    /// The views an audience is sent, as mission control shows them now.
    pub(super) fn views_for(&mut self, audience: Audience) -> Vec<View> {
        if audience == Audience::Phone {
            return self.views_away().unwrap_or_default();
        }
        let look = NoticeLook::every(usize::MAX);
        let mut kept = self.own_views_staying();
        kept.push(crate::autopilot::mission_view::ID);
        kept.push(crate::mission::work_map_view::ID);
        let mut views = self.mission_views(false, &kept, &look);
        // A row a thread, by section, as mission control has them.
        for view in views.iter_mut().filter(|v| v.id == slack_view::ID) {
            let threads = settings::is_on(Key::SLACK_THREADS);
            slack_board::in_order(&mut view.data.items, threads);
        }
        views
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

    /// A view as its items' menus are over it: what acts on every one shown
    /// is over what the app's filter leaves. The notifications' is over the
    /// sidebar's, as in a terminal, whatever the view lists. Taken once for
    /// all of a view's items, since it may be a copy of them. With the item
    /// a menu is of, over what the app shows with it chosen: of Slack's rows,
    /// its section's.
    pub(super) fn view_acted_on<'a>(
        &self,
        audience: Audience,
        view: &'a View,
        item: Option<&crate::items::Item>,
    ) -> Cow<'a, View> {
        let app = self.draws_own_views();
        let Some(app) = app.filter(|_| audience == Audience::Full) else {
            return Cow::Borrowed(view);
        };
        if item.is_some() && self.shows_a_section(app, view) {
            return Cow::Owned(self.as_shown(app, view, item));
        }
        if self.is_filtered(app, view) {
            return Cow::Owned(self.as_filtered(app, view));
        }
        Cow::Borrowed(view)
    }

    pub(super) fn item_offers(
        &self,
        facts: &MenuFacts,
        audience: Audience,
        view: &View,
        item: &crate::items::Item,
        goes_to: &dyn Fn(TabId) -> Option<String>,
    ) -> Vec<Offer> {
        let options = self.item_options_named(facts, audience, view, item, goes_to);
        let options = options.iter();
        options.map(|o| offer_of(&o.offered, &o.named)).collect()
    }

    pub(super) fn view_offers(&self, view: &View) -> Vec<Offer> {
        let options = self.view_options_away(view).into_iter();
        let options = options.filter_map(|(offered, act)| view_option_named(offered, act));
        options.map(|o| offer_of(&o.offered, &o.named)).collect()
    }

    fn item_options_named(
        &self,
        facts: &MenuFacts,
        audience: Audience,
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
        let is_app = audience == Audience::Full && self.draws_own_views().is_some();
        let mut list = self.menu_away(facts, view, item).0;
        if let Some(own) = mission_view::of(view.id).filter(|_| is_app) {
            list = own.menu_in_the_app(self, facts, item, list);
        }
        let options = list.into_iter();
        options
            .filter_map(|c| {
                let item = Box::new(item.clone());
                let away = views::kind_of(&c.act, &c.label, goes_to).and_then(|kind| {
                    let named = name_of(Some(&item), &kind, &c.act, &tab_of)?;
                    Some((kind, named))
                });
                let (kind, named, runs) = match away {
                    Some((_, named)) if is_app && runs_there(&c.act) => {
                        (Kind::Run(None), named, Runs::InTheApp(item, c.act))
                    }
                    Some((kind, named)) => (kind, named, Runs::Item(item, c.act)),
                    None if is_app => {
                        let named = name_in_the_app(&c.act)?;
                        let asks = self.in_place_question(&c.act, &item.title);
                        let kind = Kind::Run(asks.map(|(words, _)| words));
                        (kind, named, Runs::InTheApp(item, c.act))
                    }
                    None => return None,
                };
                let label = c.label;
                let offered = Offered { label, kind };
                Some(Listed {
                    offered,
                    named,
                    runs,
                })
            })
            .collect()
    }

    /// Runs one of `NAMES_IN_THE_APP`: `None` for one the client's own boxes
    /// and panes go on with.
    fn option_in_the_app(
        &mut self,
        client: ClientId,
        view: &View,
        item: &crate::items::Item,
        label: &str,
        act: Do,
    ) -> Option<Ran> {
        let notice = self.menu_away(&self.menu_facts(), view, item).1;
        let is_message = choices::is_slack_message(&view.id, item);
        let seen = is_message.then(|| item.clone());
        let after = self.pick_before(&act, label, seen.as_ref(), &notice);
        let ran = match self.in_place_run(client, act) {
            Ok(ran) => Some(ran),
            Err(act) => {
                // Done as the app, which goes to a tab alone.
                self.in_guise(client, |s| s.mission_do(client, act, label));
                None
            }
        };
        self.pick_after(notice, after);
        ran
    }

    /// What a terminal's menu of a tab holds beyond the actions on one, while
    /// the macOS app draws the views: what its client opens or changes there.
    fn tab_options_named(&self, tab: TabId) -> Vec<(Offered, Named, Do)> {
        let all = self.sidebar_all_tabs();
        let options = self.tab_choices_in_the_app(tab, &all).unwrap_or_default();
        let options = options.into_iter();
        // Actions on the tab, or on its Claude's pane, already.
        let options = options.filter(|c| {
            let act = &c.act;
            !matches!(
                act,
                Do::Answer(_) | Do::Remind(_) | Do::Pin(_) | Do::CloseTab(_)
            )
        });
        options
            .filter_map(|c| {
                let named = name_in_the_app(&c.act)?;
                let (label, kind) = (c.label, Kind::Run(None));
                Some((Offered { label, kind }, named, c.act))
            })
            .collect()
    }

    pub(super) fn tab_offers(&self, tab: TabId) -> Vec<Offer> {
        let options = self.tab_options_named(tab);
        options
            .iter()
            .map(|(o, named, _)| offer_of(o, named))
            .collect()
    }

    pub(super) fn tab_option_run(&mut self, tab: TabId, run: &Run) -> Result<Outcome, String> {
        let mut options = self.tab_options_named(tab);
        let at = meant(&options.iter().map(|(_, n, _)| n).collect::<Vec<_>>(), run)?;
        let (offered, _, act) = options.swap_remove(at);
        let client = self.draws_own_views().ok_or(GONE)?;
        // Done as the app, which goes to a tab alone.
        self.in_guise(client, |s| s.mission_do(client, act, &offered.label));
        Ok(Outcome::Done(Done::default()))
    }

    /// A view's own menu: while the macOS app draws the views, what a
    /// terminal's lists but for what mission control itself keeps (another
    /// day, a sort), and over what the app's filter leaves, but for the
    /// notifications', which is over every one the sidebar shows.
    fn view_options_named(&self, audience: Audience, view: &View) -> Vec<Listed> {
        if view.id == crate::usage::usage_view::ID {
            return Vec::new();
        }
        let app = self.draws_own_views();
        let Some(app) = app.filter(|_| audience == Audience::Full) else {
            let options = self.view_options_away(view).into_iter();
            return options
                .filter_map(|(offered, act)| view_option_named(offered, act))
                .collect();
        };
        let items = &view.data.items;
        let shown = self.as_shown(app, view, None).data.items;
        let whole = view_acts::of(Some(&view.id), items, &shown, &self.view_facts(app));
        let whole = whole.into_iter().filter_map(|(label, act)| {
            let starts = matches!(&act, Whole::Do(act) if runs_there(act));
            if let Some(kind) = views::whole_kind(&act, &label) {
                if starts {
                    let Whole::Do(work) = &act else { return None };
                    let named = name_of(None, &kind, work, &|_| None)?;
                    return Some(in_the_apps_menu(label, named, OfAView::Whole(act)));
                }
                return view_option_named(Offered { label, kind }, ViewOption::Whole(act));
            }
            let named = match &act {
                Whole::Do(act) => name_in_the_app(act)?,
                Whole::Refresh(_) => named("refresh"),
                Whole::CheckSlack { down: false } => named("check-slack"),
                Whole::CheckSlack { down: true } => named("check-connector"),
                Whole::SlackMarkRead(_) => named("mark-slack-read"),
                Whole::Shape { .. } => named("shape-ticket"),
            };
            Some(in_the_apps_menu(label, named, OfAView::Whole(act)))
        });
        // Those of its own that read no more of mission control's than
        // `own_mission` has.
        let own = mission_view::of(view.id).into_iter().flat_map(|own| {
            let acts = own.view_acts(self, &self.own_mission(app, Some(view)));
            let acts = acts.into_iter().filter(|(_, act)| own.acts_in_the_app(act));
            acts.map(|(label, act)| {
                let named = apart("act-on-view", "act", act);
                in_the_apps_menu(label, named, OfAView::Own(own, act))
            })
        });
        let plugin = view.id.plugin_name().map(|name| {
            let again = OfAView::AskAgain(name.to_string());
            in_the_apps_menu("Ask it again".into(), named("ask-plugin-again"), again)
        });
        let pause = self.pilots_pause(view);
        let pause = pause.and_then(|(offered, act)| view_option_named(offered, act));
        pause
            .into_iter()
            .chain(whole)
            .chain(own)
            .chain(plugin)
            .collect()
    }

    fn view_option_in_the_app(
        &mut self,
        client: ClientId,
        label: &str,
        act: OfAView,
    ) -> Option<Ran> {
        match act {
            OfAView::Whole(act) => match self.whole_run(act) {
                Ok(ran) => return Some(ran),
                Err(act) => self.whole_view_act(client, act, label),
            },
            OfAView::Own(own, act) => own.view_act(self, client, act),
            OfAView::AskAgain(name) => {
                self.ask_plugin_again(&name);
                return Some(Ran::Said("Asked it again.".into()));
            }
        }
        None
    }

    /// What can be done to a view or an item, asked for by itself.
    pub(super) fn menu_offers(
        &mut self,
        audience: Audience,
        on: &Target,
    ) -> Result<Vec<Offer>, String> {
        if let Some(source) = super::notices::source_named(audience, on) {
            return Ok(self.source_offers(source));
        }
        let (view, item) = self.menu_of(audience, on)?;
        let goes_to = self.goes_to(audience);
        Ok(match item {
            Some(item) => {
                let is_app = audience == Audience::Full && self.draws_own_views().is_some();
                if let Some(own) = mission_view::of(view.id).filter(|_| is_app) {
                    own.item_opened(self, &item);
                }
                let view = self.view_acted_on(audience, &view, Some(&item));
                self.item_offers(&self.menu_facts(), audience, &view, &item, &goes_to)
            }
            None => {
                let options = self.view_options_named(audience, &view);
                let options = options.iter();
                options.map(|o| offer_of(&o.offered, &o.named)).collect()
            }
        })
    }

    pub(super) fn menu_of(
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
        let mut view = views.into_iter().find(|v| v.key() == key.0).ok_or(GONE)?;
        let Some(id) = id else {
            return Ok((view, None));
        };
        if view.id == calendar_view::ID
            && let Some(other) = calendar_view::day_holding(self, &view, &id.0)
        {
            view.data = other;
        }
        let mut items = view.data.items.iter();
        let item = items
            .find(|i| crate::mission::history::own_id(i) == id.0 && !mission_views::is_header(i))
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
        if let Some(source) = super::notices::source_named(audience, &run.on) {
            return self.source_option_run(source, &run.action).map(Some);
        }
        let (view, item) = self.menu_of(audience, &run.on)?;
        if audience == Audience::Full
            && run.action == PLAY
            && let Some(file) = run.given.get(FILE).and_then(|ids| ids.first())
        {
            return self.slack_file_shown(&view, item, file);
        }
        let mut options = match &item {
            Some(item) => {
                let view = self.view_acted_on(audience, &view, Some(item));
                let goes_to = self.goes_to(audience);
                self.item_options_named(&self.menu_facts(), audience, &view, item, &goes_to)
            }
            None => self.view_options_named(audience, &view),
        };
        let at = meant(&options.iter().map(|o| &o.named).collect::<Vec<_>>(), run)?;
        let Listed { offered, runs, .. } = options.swap_remove(at);
        let done = match &offered.kind {
            Kind::Run(Some(question)) if !answered => {
                let mut asked = YesOrNo::plain(question.clone());
                if let Runs::InTheApp(item, act) = &runs {
                    let list = self.in_place_question(act, &item.title);
                    asked.list = list.map(|(_, list)| list).unwrap_or_default();
                }
                let mut held = run.clone();
                if let Runs::InTheApp(_, Do::RemoveWorktrees(dirs)) = &runs {
                    // A yes is to the worktrees the question lists.
                    let dirs = dirs.iter().map(|d| d.to_string_lossy().into_owned());
                    held.given.insert(LISTED.into(), dirs.collect());
                }
                return Ok(Some(self.frontend_asks(to, &held, asked)));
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
        let picked = match &runs {
            Runs::Item(item, act) | Runs::InTheApp(item, act) => Some((item.clone(), act.clone())),
            _ => None,
        };
        let app = self.draws_own_views();
        if let Some(app) = app.filter(|_| audience == Audience::Full)
            && let Some((item, act)) = picked
            && let Some(own) = mission_view::of(view.id)
        {
            own.picked_in_the_app(self, app, &item, &act);
        }
        let ran = match runs {
            Runs::Item(item, act) => self.item_option_run(&view, &item, &offered, act)?,
            Runs::InTheApp(item, mut act) => {
                if let Do::RemoveWorktrees(dirs) = &mut act {
                    let listed = run.given.get(LISTED).map_or(&[][..], |l| l);
                    dirs.retain(|d| listed.iter().any(|l| d.as_os_str() == l.as_str()));
                    if dirs.is_empty() {
                        return Err(GONE.into());
                    }
                }
                let client = self.draws_own_views().ok_or(GONE)?;
                match self.option_in_the_app(client, &view, &item, &offered.label, act) {
                    Some(ran) => ran,
                    None => return Ok(Some(Outcome::Done(Done::default()))),
                }
            }
            Runs::ViewInTheApp(act) => {
                let client = self.draws_own_views().ok_or(GONE)?;
                match self.view_option_in_the_app(client, &offered.label, act) {
                    Some(ran) => ran,
                    None => return Ok(Some(Outcome::Done(Done::default()))),
                }
            }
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
    fn what_autopilots_notification_leads_to_is_offered_in_the_app() {
        let leads = crate::autopilot::line::notice_choices().into_iter();
        for (_, label, act) in leads.filter(|(_, _, act)| *act != Act::Dismiss) {
            let named = name_in_the_app(&Do::Autopilot(act)).expect(label);
            assert!(is_an_option(named.name), "{label}");
        }
    }

    #[test]
    fn a_calendars_link_is_opened_by_the_apps_client_in_its_profile() {
        let link = "https://meet.google.com/x".to_string();
        assert!(runs_there(&Do::OpenCalendar(link.clone())));
        assert!(!runs_there(&Do::Open(link)));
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

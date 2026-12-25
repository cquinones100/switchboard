//! What a frontend can do, and doing it: the actions the protocol names
//! (`names`), each through the code the server's commands and the
//! workspace's own keys run, and mission control's menu options
//! (`options`). The keys' actions and the palette's commands
//! (src/mux/sides.rs) act on what a terminal has in front, not on a thing by
//! its id, so none is listed and each is refused by its name.
//!
//! Whether an action is allowed is asked in one place (`may_run`), for the
//! offers and before running it, so what is offered is what is done.

use std::collections::BTreeMap;

use switchboard_protocol::RequestId;
use switchboard_protocol::action::{
    Action, Choice, Done, Go, Kind, Need, Offer, Outcome, Takes, Target, names,
};
use switchboard_protocol::frontend::Run;
use switchboard_protocol::server::Reply;

use super::asks::YesOrNo;
use super::limits::{Audience, PHONES_ACTIONS};
use super::state::{prompt_named, tab_id};
use super::views::{choices_of, value_given, value_text};
use super::{ConnectionId, Frontends, options};
use crate::agent::screen;
use crate::mission::Ran;
use crate::mux::server::Server;
use crate::mux::sides::{Side, side};
use crate::mux::{PaneId, TabId, input, keys};
use crate::remote::places::{self, Known};
use crate::remote::protocol::{How, opened_of};
use crate::remote::serve::Remote;
use crate::remote::tab_views::tab_views_on;
use crate::settings::{self, Key};

/// Whether the phone may run an action, options aside, with its settings as
/// they are.
pub(super) fn is_the_phones(name: &str) -> bool {
    let is_on = match name {
        names::PAUSE_AUTOPILOT | names::RESUME_AUTOPILOT => settings::is_on(Key::PHONE_VIEWS),
        names::READ_AGAIN => tab_views_on(),
        names::REMIND | names::CLEAR_REMINDER => settings::is_on(Key::REMINDERS),
        _ => true,
    };
    is_on && PHONES_ACTIONS.contains(&name) || name == names::PAIR_PHONE
}

fn need(name: &str, words: &str, takes: Takes, optional: bool) -> Need {
    Need {
        name: name.into(),
        words: words.into(),
        takes,
        optional,
    }
}

/// The phone's, whatever its settings.
#[cfg(all(feature = "phone", feature = "net"))]
pub(crate) fn phones_actions() -> Vec<Action> {
    let all = own_actions().into_iter();
    all.filter(|a| PHONES_ACTIONS.contains(&a.name.as_str()))
        .collect()
}

/// What an action is about, the first its group. Those a palette's command is
/// as well (`sides::core_actions`) are grouped as it is.
fn tags_of(name: &str, on: Kind) -> &'static [&'static str] {
    match (name, on) {
        (names::READ_AGAIN, Kind::Pr) => &["github", "pr", "refresh"],
        (names::READ_AGAIN, _) => &["ticket", "refresh"],
        (names::REMIND | names::CLEAR_REMINDER, _) => &["tabs", "remind"],
        (names::FLAG | names::UNFLAG, _) => &["tabs", "sidebar"],
        (names::MARK_SEEN | names::CLOSE_TAB | names::CLOSE_MERGED_TABS, _) => &["tabs"],
        (names::NEW_CLAUDE, _) => &["tabs", "claude"],
        (names::END_PANE, _) => &["panes"],
        (names::RUN_IN_APP, _) => &["panes", "commands"],
        (names::GO_TO_PAGE, _) => &["browser"],
        (names::PAIR_PHONE, _) => &["phone"],
        (names::CLEAR_FAILED_RESTART, _) => &["switchboard", "restart"],
        (names::PAUSE_AUTOPILOT | names::RESUME_AUTOPILOT, _) => &["autopilot"],
        (names::SET, _) => &["settings"],
        _ => &["claude"],
    }
}

/// The actions the protocol names.
fn own_actions() -> Vec<Action> {
    use Takes::{Choice, ChoiceOrWords, Choices, Pictures, Words};
    let action = |name: &str, words: &str, detail: &str, on: Kind, needs: Vec<Need>| Action {
        name: name.into(),
        words: words.into(),
        detail: detail.into(),
        tags: tags_of(name, on).iter().map(|t| t.to_string()).collect(),
        on,
        needs,
    };
    vec![
        action(
            names::ANSWER,
            "Answer",
            "Words for a prompt that takes none decline it, then go to its Claude as a message.",
            Kind::Prompt,
            vec![
                need("choice", "The answer", Choices, true),
                need("words", "Your own answer", Words, true),
            ],
        ),
        action(
            names::STEP,
            "Go to another step",
            "",
            Kind::Prompt,
            vec![need("step", "The step", Choice, false)],
        ),
        action(
            names::MESSAGE,
            "Send Claude a message",
            "",
            Kind::Pane,
            vec![
                need("words", "The message", Words, true),
                need("pictures", "Pictures", Pictures, true),
            ],
        ),
        action(
            names::DECLINE_AND_SAY,
            "Decline what Claude asks, and say why",
            "For a prompt that couldn't be read.",
            Kind::Pane,
            vec![need("words", "What to do instead", Words, false)],
        ),
        action(names::STOP, "Stop Claude's turn", "", Kind::Pane, vec![]),
        action(names::MARK_SEEN, "Mark the tab seen", "", Kind::Tab, vec![]),
        action(
            names::REMIND,
            "Remind me about the tab",
            "",
            Kind::Tab,
            vec![
                need("when", "When", ChoiceOrWords, false),
                need("words", "What for", Words, true),
            ],
        ),
        action(
            names::CLEAR_REMINDER,
            "Clear the tab's reminder",
            "",
            Kind::Tab,
            vec![],
        ),
        action(names::FLAG, "Flag the tab", "", Kind::Tab, vec![]),
        action(names::UNFLAG, "Unflag the tab", "", Kind::Tab, vec![]),
        action(
            names::CLOSE_TAB,
            "Close the tab",
            "Asks first when it ends a program someone may be looking at, and in the macOS app whenever one runs in it, or its worktree can go with it.",
            Kind::Tab,
            vec![],
        ),
        action(
            names::END_PANE,
            "End the pane",
            "Asks first when it ends a program someone may be looking at, in the macOS app while Settings' confirm_close is on.",
            Kind::Pane,
            vec![],
        ),
        action(
            names::NEW_CLAUDE,
            "Open a tab running Claude",
            "The directories picked before come first, then the one you're in. Claude starts from your shell, which stays in the tab when it exits.",
            Kind::Nothing,
            vec![
                need("place", "Where", ChoiceOrWords, false),
                need("words", "What to start it with", Words, true),
            ],
        ),
        action(
            names::NEW_CLAUDE,
            "Open a tab running Claude",
            "In a place as M-t lists them there, the tab's own directory among them.",
            Kind::Tab,
            vec![
                need("place", "Where", ChoiceOrWords, false),
                need("words", "What to start it with", Words, true),
            ],
        ),
        action(
            names::CLOSE_MERGED_TABS,
            "Close every merged tab",
            "Their worktrees are removed too, but for one with changes not committed.",
            Kind::Nothing,
            vec![],
        ),
        action(names::READ_AGAIN, "Read the PR again", "", Kind::Pr, vec![]),
        action(
            names::READ_AGAIN,
            "Read the ticket again",
            "",
            Kind::Ticket,
            vec![],
        ),
        action(
            names::PAUSE_AUTOPILOT,
            crate::remote::views::PAUSE,
            "",
            Kind::View,
            vec![],
        ),
        action(
            names::RESUME_AUTOPILOT,
            crate::remote::views::RESUME,
            "",
            Kind::View,
            vec![],
        ),
        action(
            names::SET,
            "Change the setting",
            "",
            Kind::Setting,
            vec![need("value", "Its value", ChoiceOrWords, false)],
        ),
        action(
            names::RUN_IN_APP,
            "Run a command of the app in the pane",
            "",
            Kind::Pane,
            vec![need("command", "The command", Choice, false)],
        ),
        action(
            names::GO_TO_PAGE,
            "Go to an address in the pane's page",
            "Or to a search for the words typed.",
            Kind::Pane,
            vec![need("address", "The address", Words, false)],
        ),
        action(
            names::CLEAR_FAILED_RESTART,
            "Clear the failed restart from the sidebar",
            "As reading why it failed there does, in every sidebar.",
            Kind::Nothing,
            vec![],
        ),
        action(
            names::PAIR_PHONE,
            "Pair a phone",
            "The code it shows is asked for on the computer.",
            Kind::Nothing,
            vec![need("device", "Its name", Words, false)],
        ),
    ]
}

/// What a question about several tabs is held back with: the ones it lists.
const LISTED: &str = "tabs";

fn kind_of(on: &Target) -> Kind {
    match on {
        Target::Nothing => Kind::Nothing,
        Target::Tab { .. } => Kind::Tab,
        Target::Pane { .. } => Kind::Pane,
        Target::Prompt { .. } => Kind::Prompt,
        Target::Pr { .. } => Kind::Pr,
        Target::Ticket { .. } => Kind::Ticket,
        Target::Note { .. } => Kind::Note,
        Target::View { .. } => Kind::View,
        Target::Item { .. } => Kind::Item,
        Target::Notification { .. } => Kind::Notification,
        Target::Setting { .. } => Kind::Setting,
        Target::Job { .. } => Kind::Job,
    }
}

fn choice(value: impl Into<String>, words: impl Into<String>) -> Choice {
    Choice {
        value: value.into(),
        words: words.into(),
        detail: String::new(),
        group: None,
    }
}

/// A Claude started from a tab, the phone's alone: a frontend that says which
/// tab is in front of it (`Looking`) has its directory with the one on
/// nothing, and its palette would list both.
fn is_a_claude_from_a_tab(action: &Action) -> bool {
    action.name == names::NEW_CLAUDE && action.on == Kind::Tab
}

/// The places a Claude can be started in, as M-t lists them.
fn place_choices(known: &Known) -> Vec<Choice> {
    let places = places::place_choices(known).into_iter();
    places.map(|place| choice(place.clone(), place)).collect()
}

/// What was given for a need, by its name.
struct Given<'a>(&'a BTreeMap<String, Vec<String>>);

impl Given<'_> {
    fn all(&self, name: &str) -> &[String] {
        self.0.get(name).map_or(&[], Vec::as_slice)
    }

    fn one(&self, name: &str) -> &str {
        self.all(name).first().map_or("", |s| s.trim())
    }

    fn needed(&self, name: &str) -> Result<&str, String> {
        match self.one(name) {
            "" => Err(format!("It needs {name}.")),
            given => Ok(given),
        }
    }
}

fn said(text: &str) -> Option<Outcome> {
    Some(Outcome::Done(Done {
        say: Some(text.trim().to_string()).filter(|t| !t.is_empty()),
        ..Done::default()
    }))
}

impl Server {
    /// The actions an audience may run, the options of menus aside, which
    /// are given with what they are on.
    pub(super) fn actions_part(&self, audience: Audience) -> Vec<Action> {
        let all = own_actions().into_iter();
        all.filter(|a| cfg!(feature = "phone") || a.name != names::PAIR_PHONE)
            .filter(|a| audience == Audience::Full || is_the_phones(&a.name))
            .filter(|a| audience == Audience::Phone || !is_a_claude_from_a_tab(a))
            .collect()
    }

    /// The tab a tab or a pane named is, once an audience sees it.
    fn tab_named(&self, audience: Audience, on: &Target) -> Result<TabId, String> {
        let tab = match on {
            Target::Tab { tab } => TabId(tab.0),
            Target::Pane { pane } => {
                let pane = PaneId(pane.0);
                self.seen_pane(audience, pane)?;
                return Ok(self.panes[&pane].tab);
            }
            _ => return Err("That isn't a tab.".into()),
        };
        if self.session_of_tab(tab).is_none() {
            return Err("That tab has closed.".into());
        }
        if audience == Audience::Phone {
            self.claude_of(tab)?;
        }
        Ok(tab)
    }

    pub(super) fn claude_of(&self, tab: TabId) -> Result<PaneId, String> {
        self.tab_claude_pane(tab)
            .filter(|pane| self.remote_runs_claude(*pane).is_ok())
            .ok_or_else(|| "That tab isn't running Claude.".into())
    }

    /// Whether an action may be run on a thing now, or why not.
    fn may_run(&mut self, audience: Audience, name: &str, on: &Target) -> Result<(), String> {
        match on {
            Target::Tab { .. } => {
                let tab = self.tab_named(audience, on)?;
                self.may_run_on_tab(name, tab)
            }
            Target::Pane { pane } => {
                let pane = PaneId(pane.0);
                self.seen_pane(audience, pane)?;
                self.may_run_on_pane(name, pane)
            }
            Target::Prompt { prompt } => {
                let gone = "That prompt is gone: look at it again.";
                let (pane, _) = prompt_named(prompt).ok_or(gone)?;
                self.seen_pane(audience, pane)?;
                let showing = self.prompt_showing(prompt).ok_or(gone)?;
                if name == names::STEP && showing.steps.is_empty() {
                    return Err("It is a single question.".into());
                }
                Ok(())
            }
            Target::Pr { .. } | Target::Ticket { .. } | Target::Note { .. } => {
                self.outside_seen(audience, on)?;
                if name == names::READ_AGAIN {
                    self.read_again_by(audience, on)?;
                }
                Ok(())
            }
            Target::Setting { setting } => settings::shown_settings()
                .iter()
                .find(|s| s.key == *setting)
                .map(|_| ())
                .ok_or_else(|| format!("There is no setting named {setting}.")),
            Target::Nothing if name == names::CLOSE_MERGED_TABS => {
                let has_merged = !self.merged_tabs_in_front().is_empty();
                has_merged.then_some(()).ok_or("No tab is merged.".into())
            }
            Target::Nothing if name == names::CLEAR_FAILED_RESTART => self
                .restart_has_failed()
                .then_some(())
                .ok_or("No restart has failed.".into()),
            _ => Ok(()),
        }
    }

    fn may_run_on_tab(&self, name: &str, tab: TabId) -> Result<(), String> {
        let opts = self.tabs.get(&tab).map(|t| &t.opts);
        let has_reminder = opts.is_some_and(|o| o.contains_key("@remind_at"));
        let is_flagged = self.is_flagged(tab);
        match name {
            names::REMIND | names::CLEAR_REMINDER if !settings::is_on(Key::REMINDERS) => {
                Err("Reminders are off in Settings.".into())
            }
            names::CLEAR_REMINDER if !has_reminder => Err("It has no reminder.".into()),
            names::FLAG if is_flagged => Err("It is flagged already.".into()),
            names::UNFLAG if !is_flagged => Err("It isn't flagged.".into()),
            _ => Ok(()),
        }
    }

    fn may_run_on_pane(&self, name: &str, pane: PaneId) -> Result<(), String> {
        let remote = self.part::<Remote>();
        match name {
            names::MESSAGE => {
                remote.claude_pane(self, pane)?;
                remote.takes_message(self, pane, false, None)
            }
            names::STOP => {
                remote.claude_pane(self, pane)?;
                remote.stoppable(self, pane)
            }
            names::DECLINE_AND_SAY => {
                remote.claude_pane(self, pane)?;
                if remote.prompt_of(self, pane).is_some() {
                    return Err("Its prompt can be read: answer that.".into());
                }
                if !remote.asking(self, pane) || remote.at_its_box(self, pane) {
                    return Err("Its Claude isn't asking anything.".into());
                }
                Ok(())
            }
            names::RUN_IN_APP => {
                self.app_in(pane).ok_or("It has no app with commands.")?;
                Ok(())
            }
            names::GO_TO_PAGE => {
                self.page_in(pane).ok_or("It shows no page.")?;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    // ── Offers ──────────────────────────────────────────────────────────────

    pub(super) fn offers_asked(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        request: RequestId,
        on: &Target,
    ) -> Result<Option<Reply>, String> {
        if matches!(on, Target::View { .. } | Target::Item { .. }) {
            let offers = self.menu_offers(audience, on)?;
            return Ok(Some(Reply::Offers { offers }));
        }
        // One that has gone is refused rather than given refusals alone.
        match on {
            Target::Tab { .. } => drop(self.tab_named(audience, on)?),
            Target::Pane { pane } => self.seen_pane(audience, PaneId(pane.0))?,
            _ => {}
        }
        let kind = kind_of(on);
        let actions = self.actions_part(audience).into_iter();
        let actions: Vec<Action> = actions.filter(|a| a.on == kind).collect();
        let mut offers: Vec<Offer> = Vec::new();
        for action in actions {
            let why_not = self.may_run(audience, &action.name, on).err();
            if action.name == names::CLEAR_FAILED_RESTART && why_not.is_some() {
                continue;
            }
            let asks = why_not.is_none() && self.would_end(to, &action.name, on).is_some();
            offers.push(Offer {
                choices: self.choices_for(&action.name, on),
                words: action.words,
                action: action.name,
                allowed: why_not.is_none(),
                why_not,
                asks,
            });
        }
        if let Target::Tab { tab } = on
            && audience == Audience::Full
        {
            offers.extend(self.tab_offers(TabId(tab.0)));
        }
        if !matches!(on, Target::Nothing | Target::Tab { .. }) {
            return Ok(Some(Reply::Offers { offers }));
        }
        // The places are read from Claude Code's sessions.
        let known = self.places_known(to, audience, on);
        self.frontend_reads(to, request, move || {
            let places = place_choices(&known);
            for offer in &mut offers {
                if offer.action == names::NEW_CLAUDE {
                    offer.choices.insert("place".into(), places.clone());
                }
            }
            Ok(Reply::Offers { offers })
        });
        Ok(None)
    }

    /// What the places to start Claude in are listed from: the directory of
    /// the tab it is asked of, else of the one in front of the one asking, as
    /// M-t lists them. A phone asking of no tab has your home, by which its
    /// choice is checked as it runs.
    fn places_known(&self, asking: ConnectionId, audience: Audience, on: &Target) -> Known {
        let connection = self.part::<Frontends>().connections.get(&asking);
        let looking = connection.and_then(|c| c.looking.as_ref());
        let looking = looking.filter(|_| audience == Audience::Full);
        let in_front = looking.and_then(|l| self.tabs.get(&TabId(l.tab.as_ref()?.0)));
        let pane = self.pane_asked_from(on).or(in_front.map(|tab| tab.active));
        let here = pane.and_then(|pane| self.pane_own_dir(pane));
        Known {
            home: crate::paths::home(),
            here: here.unwrap_or_else(crate::paths::home),
            pane_dirs: crate::work::serve::pane_dirs(self),
        }
    }

    /// The pane whose directory leads the places of a tab: its Claude's,
    /// else its first.
    fn pane_asked_from(&self, on: &Target) -> Option<PaneId> {
        let Target::Tab { tab } = on else {
            return None;
        };
        let tab = TabId(tab.0);
        let first = || self.tab_panes(tab).first().copied();
        self.tab_claude_pane(tab).or_else(first)
    }

    /// The choices for what an action needs of a thing.
    fn choices_for(&mut self, name: &str, on: &Target) -> BTreeMap<String, Vec<Choice>> {
        let (need, choices): (&str, Vec<Choice>) = match (name, on) {
            (names::ANSWER, Target::Prompt { prompt }) => {
                let showing = self.prompt_showing(prompt);
                let submits = showing.as_ref().is_some_and(|p| p.several);
                let own_words = showing.as_ref().and_then(|p| p.words);
                let options = showing.into_iter().flat_map(|p| p.options);
                let options = options.filter(|o| Some(o.number) != own_words);
                let mut choices: Vec<Choice> = options
                    .map(|o| Choice {
                        detail: o.detail.clone(),
                        ..choice(o.number.to_string(), o.words)
                    })
                    .collect();
                choices.extend(submits.then(|| choice("submit", "Submit")));
                ("choice", choices)
            }
            (names::STEP, Target::Prompt { prompt }) => {
                let steps = self.prompt_showing(prompt).map(|p| p.steps);
                let steps = steps.unwrap_or_default().into_iter();
                let around = [choice("back", "Back"), choice("forward", "Forward")];
                let named = steps.map(|s| choice(s.name.clone(), s.name));
                ("step", around.into_iter().chain(named).collect())
            }
            (names::REMIND, _) => {
                let times = crate::mission::remind::choices_at(&crate::util::local_now());
                let times = times.into_iter().map(|(label, clock)| Choice {
                    detail: clock,
                    ..choice(label, label)
                });
                ("when", times.collect())
            }
            (names::RUN_IN_APP, Target::Pane { pane }) => {
                let apps = &self.part::<Frontends>().apps;
                ("command", apps.of(PaneId(pane.0)).to_vec())
            }
            (names::SET, Target::Setting { setting }) => {
                let mut all = settings::shown_settings().into_iter();
                let one = all.find(|s| s.key == *setting);
                let is_on_off = |s: &settings::Setting| s.choices.is_none() && s.typed.is_none();
                let choices = match &one {
                    Some(s) if is_on_off(s) => vec![choice("true", "On"), choice("false", "Off")],
                    one => one.as_ref().map(choices_of).unwrap_or_default(),
                };
                ("value", choices)
            }
            _ => return BTreeMap::new(),
        };
        if choices.is_empty() {
            return BTreeMap::new();
        }
        BTreeMap::from([(need.to_string(), choices)])
    }

    // ── Running one ─────────────────────────────────────────────────────────

    /// Runs an action, `answered` once the question it asks has had a yes.
    /// `None` when it is answered once its work is done.
    pub(super) fn frontend_run(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        run: &Run,
        answered: bool,
    ) -> Option<Outcome> {
        self.run_asked(to, audience, run, answered)
            .unwrap_or_else(|why| Some(Outcome::Refused { why }))
    }

    fn run_asked(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        run: &Run,
        answered: bool,
    ) -> Result<Option<Outcome>, String> {
        let name = run.action.as_str();
        let is_pilots = matches!(name, names::PAUSE_AUTOPILOT | names::RESUME_AUTOPILOT);
        if is_pilots || options::is_an_option(name) {
            if audience == Audience::Full && matches!(run.on, Target::Tab { .. }) {
                let tab = self.tab_named(audience, &run.on)?;
                return self.tab_option_run(tab, run).map(Some);
            }
            return self.option_run(to, audience, run, answered);
        }
        let mut actions = self.actions_part(audience).into_iter();
        if !actions.any(|a| a.name == name && a.on == kind_of(&run.on)) {
            let palettes = keys::Action::parse(name).and_then(|a| side(&a));
            return Err(match palettes {
                Some(Side::Frontend) => {
                    format!("{name} is the frontend's own: it does that itself.")
                }
                _ => format!("This frontend can't run {name} on that."),
            });
        }
        self.may_run(audience, name, &run.on)?;
        if !answered && self.frontend_offers_removal(to, audience, run) {
            return Ok(None);
        }
        if !answered && let Some(asked) = self.would_end(to, name, &run.on) {
            let mut held = run.clone();
            if name == names::CLOSE_MERGED_TABS {
                // A yes is to the tabs the question lists.
                let listed = self
                    .merged_tabs_in_front()
                    .iter()
                    .map(|t| t.0.to_string())
                    .collect();
                held.given.insert(LISTED.into(), listed);
            }
            return Ok(Some(self.frontend_asks(to, &held, asked)));
        }
        let given = Given(&run.given);
        match &run.on {
            Target::Prompt { prompt } => self.run_on_prompt(audience, name, prompt, &given),
            Target::Tab { .. } if name == names::NEW_CLAUDE => {
                self.run_new_claude(to, audience, run, &given)
            }
            Target::Tab { .. } => {
                let tab = self.tab_named(audience, &run.on)?;
                self.run_on_tab(audience, name, tab, &given)
            }
            Target::Pane { pane } => self.run_on_pane(audience, name, PaneId(pane.0), &given),
            Target::Pr { .. } | Target::Ticket { .. } => {
                self.read_again(audience, &run.on, crate::remote::shown::Why::Asked)?;
                Ok(said(""))
            }
            Target::Setting { setting } => self.run_set(setting, &given),
            _ => match name {
                names::CLOSE_MERGED_TABS => self.run_close_merged(to, run, &given),
                names::NEW_CLAUDE => self.run_new_claude(to, audience, run, &given),
                names::CLEAR_FAILED_RESTART => {
                    self.clear_failed_restart();
                    Ok(said(""))
                }
                names::PAIR_PHONE => self
                    .frontend_pairs(given.needed("device")?)
                    .map(|job| Some(Outcome::Started { job })),
                _ => Err(format!("There is no action named {name}.")),
            },
        }
    }

    fn run_on_prompt(
        &mut self,
        audience: Audience,
        name: &str,
        id: &switchboard_protocol::PromptId,
        given: &Given,
    ) -> Result<Option<Outcome>, String> {
        let gone = "That prompt is gone: look at it again.";
        let (pane, hash) = prompt_named(id).ok_or(gone)?;
        let showing = self.prompt_showing(id).ok_or(gone)?;
        let words = given.one("words");
        if name == names::ANSWER && !words.is_empty() && !showing.before_session {
            // Nothing in the app declines a prompt by typing.
            if audience == Audience::Phone && showing.words.is_none() {
                return Err("That prompt takes no words of your own.".into());
            }
            if !given.all("choice").is_empty() {
                return Err("Choose its options and answer in words one after the other.".into());
            }
            // Ticked beside the options, for `submit` to send.
            if showing.several && showing.words.is_some() {
                let from = audience.name();
                self.with(|r: &mut Remote, ctx| r.reply(ctx, pane, words, Some(&hash), from))?;
                return Ok(said(""));
            }
            self.reply_to(pane, Some(hash), words, audience.name())?;
            return Ok(said(""));
        }
        if name == names::ANSWER && given.all("choice") == ["cancel"] {
            return self.cancel_prompt(audience, pane);
        }
        let step = (name == names::STEP)
            .then(|| given.needed("step"))
            .transpose()?;
        let reply = match step {
            Some(_) => String::new(),
            None => given.all("choice").join(" "),
        };
        if step.is_none() && reply.trim().is_empty() {
            return Err("It needs an answer.".into());
        }
        if step.is_none() {
            let options = showing.options.iter().map(|o| o.number);
            let options: Vec<_> = options.filter(|n| Some(*n) != showing.words).collect();
            is_an_answer(&reply, &options, showing.several)?;
        }
        let how = How {
            from: Some(audience.name()),
            expect: Some(&hash),
            step,
            dialog: showing.before_session,
            after_draft: false,
        };
        let is_stepped = how.step.is_some();
        let done = self.with(|r: &mut Remote, ctx| r.answer(ctx, pane, &reply, false, how))?;
        let is_ticked = showing.several && !reply.trim().eq_ignore_ascii_case("submit");
        if !is_stepped && !is_ticked && !showing.before_session {
            self.answered(pane, hash);
        }
        Ok(said(&done.stdout))
    }

    /// Esc at the prompt a pane shows.
    fn cancel_prompt(
        &mut self,
        audience: Audience,
        pane: PaneId,
    ) -> Result<Option<Outcome>, String> {
        // The phone's own commands decline nothing.
        if audience == Audience::Phone {
            return Err("The phone doesn't cancel a prompt.".into());
        }
        if self.scrolled_back(pane) {
            return Err(
                "Its Claude's view is scrolled up past what it waits on: scroll it down.".into(),
            );
        }
        let esc = input::Key::new(input::KeyCode::Esc, input::Mods::NONE);
        self.press(pane, vec![screen::Press::Key(esc)]);
        self.agents.wait_answered(pane, true);
        if let Some(tab) = self.panes.get(&pane).map(|slot| slot.tab) {
            let remote = self.part::<Remote>();
            remote.did(self, audience.name(), tab, "Canceled what it asked");
        }
        Ok(said(""))
    }

    fn run_on_tab(
        &mut self,
        audience: Audience,
        name: &str,
        tab: TabId,
        given: &Given,
    ) -> Result<Option<Outcome>, String> {
        let from = audience.name();
        let reply = match name {
            names::MARK_SEEN => {
                self.mark_seen(tab);
                self.waits_seen(tab);
                self.part::<Remote>().did(self, from, tab, "Marked seen");
                return Ok(said(""));
            }
            names::REMIND => {
                let (when, note) = (given.needed("when")?, given.one("words"));
                self.with(|r: &mut Remote, ctx| {
                    r.remind_tab(ctx, tab, Some(when), note, Some(from))
                })?
            }
            names::CLEAR_REMINDER => {
                self.with(|r: &mut Remote, ctx| r.remind_tab(ctx, tab, None, "", Some(from)))?
            }
            names::FLAG | names::UNFLAG => {
                let flag = name == names::FLAG;
                self.set_pin(tab, flag);
                let what = if flag { "Pinned it" } else { "Unpinned it" };
                self.part::<Remote>().did(self, from, tab, what);
                return Ok(said(""));
            }
            names::CLOSE_TAB => self.with(|r: &mut Remote, ctx| r.close_tab(ctx, tab, from)),
            _ => return Err(format!("There is no action named {name} on a tab.")),
        };
        Ok(said(&reply.stdout))
    }

    fn run_on_pane(
        &mut self,
        audience: Audience,
        name: &str,
        pane: PaneId,
        given: &Given,
    ) -> Result<Option<Outcome>, String> {
        use crate::remote::images;
        let from = audience.name();
        let how = How {
            from: Some(from),
            ..How::default()
        };
        let reply = match name {
            names::MESSAGE => {
                let dir = images::dir();
                let paths: Option<Vec<_>> = given
                    .all("pictures")
                    .iter()
                    .map(|name| images::path_of(&dir, name))
                    .collect();
                let paths = paths.ok_or("One of its pictures is gone.")?;
                let text = with_paths(given.one("words"), &paths);
                self.with(|r: &mut Remote, ctx| r.answer(ctx, pane, &text, true, how))?
            }
            names::DECLINE_AND_SAY => {
                self.reply_to(pane, None, given.needed("words")?, from)?;
                return Ok(said(""));
            }
            names::STOP => self.with(|r: &mut Remote, ctx| r.stop(ctx, pane, Some(from), false))?,
            names::END_PANE => {
                // A tab's Notes has its note remembered first.
                self.with(|notes: &mut crate::notes::serve::Notes, ctx| notes.close(ctx, pane));
                if self.page_in(pane).is_some() {
                    crate::views::Views::close_view(self, pane);
                } else {
                    self.kill_pane(pane);
                }
                return Ok(said(""));
            }
            names::RUN_IN_APP => {
                let command = given.needed("command")?;
                let is_offered = |c: &Choice| c.value == command;
                let apps = &self.part::<Frontends>().apps;
                if !apps.of(pane).iter().any(is_offered) {
                    return Err(format!("The app there doesn't offer {command} now."));
                }
                let (_, socket) = self.app_in(pane).ok_or("It has no app with commands.")?;
                crate::notes::serve::tell_at(socket, format!("run {command}"));
                return Ok(said(""));
            }
            names::GO_TO_PAGE => {
                self.frontend_goes(pane, given.needed("address")?)?;
                return Ok(said(""));
            }
            _ => return Err(format!("There is no action named {name} on a pane.")),
        };
        Ok(said(&reply.stdout))
    }

    fn run_set(&mut self, name: &str, given: &Given) -> Result<Option<Outcome>, String> {
        // An empty one is a choice of some settings.
        let value = given.all("value").first().ok_or("It needs value.")?;
        let setting = settings::shown_settings()
            .into_iter()
            .find(|s| s.key == name)
            .ok_or_else(|| format!("There is no setting named {name}."))?;
        let value = value_given(&setting, value)
            .ok_or_else(|| format!("{} doesn't take \"{value}\".", setting.label))?;
        if setting.is_missing_folder(&value) {
            return Err(format!("{} isn't a folder.", value_text(&value)));
        }
        match self.set_setting(name, value) {
            Some(why) => Err(why),
            None => Ok(said("")),
        }
    }

    fn run_close_merged(
        &mut self,
        to: ConnectionId,
        run: &Run,
        given: &Given,
    ) -> Result<Option<Outcome>, String> {
        let listed = given.all(LISTED).iter().filter_map(|t| t.parse().ok());
        let closed = self.merged_closed(&listed.map(TabId).collect::<Vec<_>>());
        let closed = closed.ok_or(crate::mission::NONE_LEFT)?;
        let reply = self.frontend_finishes(to, run.request.clone(), |out| Done {
            say: Some(out),
            ..Done::default()
        });
        let tx = self.tx.clone();
        let said = Box::pin(async move {
            let said = closed.await;
            // As a terminal's busy box leaves it to do (`After::Worktrees`).
            let reread = super::Later(Box::new(|server: &mut Server| {
                crate::mux::part::Ctx::mission_worktrees_removed(server);
            }));
            let _ = tx.send(crate::mux::server::Event::to::<super::Frontends>(
                super::FrontendsEvent::Later(reread),
            ));
            Ok(Some(said))
        });
        self.answer_ran(Ran::Later(said), reply);
        Ok(None)
    }

    /// A Claude started, in one of the places listed for the phone and in
    /// any directory for the rest.
    fn run_new_claude(
        &mut self,
        to: ConnectionId,
        audience: Audience,
        run: &Run,
        given: &Given,
    ) -> Result<Option<Outcome>, String> {
        let place = given.needed("place")?;
        let mut args: Vec<&str> = vec!["-s", audience.name(), "-c", place];
        let from = self.pane_asked_from(&run.on).map(|p| p.to_string());
        if let Some(from) = &from {
            args.extend(["-p", from]);
        }
        if audience == Audience::Full {
            args.extend(["-a", "-k"]);
        }
        args.extend(["--", given.one("words")]);
        let args: Vec<String> = args.into_iter().map(str::to_string).collect();
        let reply = self.frontend_finishes(to, run.request.clone(), |out| {
            let opened = opened_of(&out);
            let tab = opened.as_ref().and_then(|o| o.tab.parse::<TabId>().ok());
            Done {
                say: opened.map(|o| format!("Opened it in {}.", o.said)),
                go: tab.map(|tab| Go::Tab { tab: tab_id(tab) }),
                ..Done::default()
            }
        });
        self.with(|r: &mut Remote, ctx| r.claude_tab_asked(ctx, &args, reply));
        Ok(None)
    }

    // ── Asking first ────────────────────────────────────────────────────────

    /// What closing a tab or ending a pane would end that is on a screen
    /// `asking` hasn't said is its own: the question, and a line for each
    /// program. `None` when it ends nothing there, or only shows a page. The
    /// macOS app is asked about whatever the tab runs, hidden or parked too,
    /// and about a pane while "Ask before closing a pane" is on, as `M-b &`
    /// and `M-b x` ask: that setting is no part of the first.
    pub(super) fn would_end(
        &self,
        asking: ConnectionId,
        name: &str,
        on: &Target,
    ) -> Option<YesOrNo> {
        if name == names::CLOSE_MERGED_TABS {
            let merged = self.merged_tabs_in_front();
            let (words, list) = self.close_merged_question(&merged);
            return (!merged.is_empty()).then_some(YesOrNo {
                words,
                list,
                no: "Cancel",
                yes: "Close Them",
                ends: true,
            });
        }
        let is_the_app = self.frontend_is_the_app(asking);
        if is_the_app && name == names::END_PANE && !settings::is_on(Key::CONFIRM_CLOSE) {
            return None;
        }
        let (panes, words, yes) = match (name, on) {
            (names::CLOSE_TAB, Target::Tab { tab }) => {
                let words = "Close the tab? These are still running and will end:";
                let tab = TabId(tab.0);
                let panes = if is_the_app {
                    self.panes_with_parked(tab)
                } else {
                    self.tab_panes(tab)
                };
                (panes, words, "Close Tab")
            }
            (names::END_PANE, Target::Pane { pane }) if self.page_in(PaneId(pane.0)).is_some() => {
                return None;
            }
            (names::END_PANE, Target::Pane { pane }) => {
                let words = "End the pane? This is still running and will end:";
                (vec![PaneId(pane.0)], words, "End Pane")
            }
            _ => return None,
        };
        let list: Vec<String> = panes
            .into_iter()
            .filter(|pane| is_the_app || self.shown_elsewhere(asking, *pane))
            .filter_map(|pane| {
                let program = self.running(pane)?;
                let tab = self.panes.get(&pane)?.tab;
                let name = self.tabs.get(&tab)?.display_name().to_string();
                Some(format!("{program} in tab {} {name}", self.tab_number(tab)))
            })
            .collect();
        (!list.is_empty()).then(|| YesOrNo {
            words: words.into(),
            list,
            no: "Cancel",
            yes,
            ends: true,
        })
    }
}

/// What is typed into Claude for a message: its words, then each picture's
/// full path on a line of its own.
fn with_paths(words: &str, pictures: &[std::path::PathBuf]) -> String {
    let words = Some(words.trim().to_string()).filter(|w| !w.is_empty());
    let paths = pictures.iter().map(|p| p.display().to_string());
    let lines: Vec<String> = words.into_iter().chain(paths).collect();
    lines.join("\n")
}

/// Whether the choices sent answer a prompt with these options, or why not:
/// Claude's own reading of a reply takes any other for words to type in.
fn is_an_answer(reply: &str, options: &[u32], takes_several: bool) -> Result<(), String> {
    let chosen: Vec<&str> = reply.split_whitespace().collect();
    if takes_several && chosen == ["submit"] {
        return Ok(());
    }
    if takes_several && chosen.contains(&"submit") {
        return Err("Choose its options first, then submit by itself.".into());
    }
    if chosen.len() > 1 && !takes_several {
        return Err("That prompt takes one answer.".into());
    }
    let is_offered = |n: &&str| options.iter().any(|o| o.to_string() == **n);
    if !chosen.iter().all(is_offered) {
        return Err(format!("\"{reply}\" isn't one of its options."));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paths_are_typed_after_the_words_a_line_each() {
        let paths = ["/s/a.png".into(), "/s/b.jpg".into()];
        assert_eq!(
            with_paths(" Wraps on my phone too \n", &paths),
            "Wraps on my phone too\n/s/a.png\n/s/b.jpg"
        );
        assert_eq!(with_paths("", &paths[..1]), "/s/a.png");
        assert_eq!(with_paths("just words", &[]), "just words");
    }

    #[test]
    fn only_what_a_prompt_offers_is_an_answer() {
        let several = |reply| is_an_answer(reply, &[1, 2, 3], true).is_ok();
        assert!(several("1") && several("1 3") && several("submit"));
        assert!(!several("1 3 submit") && !several("4") && !several("hello"));
        let one = |reply| is_an_answer(reply, &[1, 2, 3], false).is_ok();
        assert!(one("2"));
        assert!(!one("1 2") && !one("submit"));
    }

    #[test]
    fn every_action_named_on_a_thing_is_told_apart() {
        let mut seen = std::collections::HashSet::new();
        for action in own_actions() {
            assert!(
                seen.insert((action.name.clone(), format!("{:?}", action.on))),
                "{} is listed twice",
                action.name
            );
        }
    }

    #[test]
    fn the_phones_actions_are_all_there() {
        let all = own_actions();
        for name in PHONES_ACTIONS {
            assert!(all.iter().any(|a| a.name == name), "{name}");
        }
        assert!(!is_the_phones(names::END_PANE));
        assert!(!is_the_phones(names::SET));
    }
}

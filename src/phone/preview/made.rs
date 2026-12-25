//! The phone preview's made-up workspace, answering in the core protocol as
//! the server answers a phone (src/mux/frontends): the parts an app follows,
//! what it asks for, and what it runs, which changes only what is held here.
//! An answer clears its question, a message adds a turn, a menu's option
//! says it ran. What it holds starts as `demo::phone` makes it, and a
//! question is asked first where the server asks one.

use std::collections::HashMap;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::Value;
use switchboard_protocol as wire;
use switchboard_protocol::QuestionId;
use switchboard_protocol::action::{
    Answer, Asked, Choice, Done, Go, Kind, Offer, Outcome, Question, Target, names,
};
use switchboard_protocol::frontend::{FrontendMessage, Run, Wanted};
use switchboard_protocol::server::{Reply, ServerMessage, Welcome};
use switchboard_protocol::state::{self as is, Holds, Part, PartKind, Who};

use crate::demo::phone::{self as made_up, Tab};
use crate::mission::remind;
use crate::mux::PaneId;
use crate::mux::frontends::making;
use crate::remote::images;
use crate::sidebar::model::TabState;
use crate::util;

const GONE: &str = "That has changed since the menu opened.";
const NO_PROMPT: &str = "the question it answers is no longer showing";
const NO_TAB: &str = "no such Claude tab";

/// What running an action came to, and the tab whose made-up Claude goes on
/// from it, replying a moment later.
type Ran = Result<(Done, Option<PaneId>), String>;

fn done(words: impl Into<String>) -> Done {
    Done {
        say: Some(words.into()),
        ..Done::default()
    }
}

/// What one need of an action was given.
fn given<'a>(run: &'a Run, need: &str) -> &'a [String] {
    run.given.get(need).map_or(&[], Vec::as_slice)
}

fn one<'a>(run: &'a Run, need: &str) -> &'a str {
    given(run, need).first().map_or("", |g| g.trim())
}

fn choice(value: &str, words: &str, detail: String) -> Choice {
    Choice {
        value: value.into(),
        words: words.into(),
        detail,
        group: None,
    }
}

/// The options ticked, or none ticked yet.
fn is_ticked(option: &is::PromptOption) -> bool {
    option.ticked == Some(true)
}

pub struct Made {
    tabs: Vec<Tab>,
    /// Mission control's views, as the panel lists them.
    views: Vec<is::View>,
    /// The images the app sent, by the name answered.
    images: HashMap<String, Vec<u8>>,
    /// Whether the made-up server is reached.
    pub live: bool,
    /// How many questions and images were made, for their names.
    made: u64,
    /// The options asked about first, until they are answered.
    asked: HashMap<u64, Run>,
    /// How many times the tabs were reset, so a reply due from before a
    /// reset changes nothing after it.
    pub resets: u64,
    /// The two-question tab's step shown and the option chosen for each
    /// question so far (`made_up::theme_prompt`).
    theme: (usize, [Option<u32>; 2]),
    /// The form's place chosen and its note typed, on the tab whose screen
    /// shows a form the app can't read (`made_up::form_screen`), and what
    /// is typed in every other tab's prompt box, by pane.
    form: (usize, String),
    typed: HashMap<PaneId, String>,
    /// How many new builds the frame's tap with one made wait: the build
    /// the app is told of and stamped with is the clone's with `+new<n>`
    /// after it, a newer one each time.
    pub newer: u32,
    /// What each tapped push led to, as the page reported it (`tap::line`).
    pub taps: Vec<String>,
}

impl Made {
    pub fn new() -> Made {
        let now = util::now_ms();
        Made {
            tabs: made_up::tabs(now),
            views: made_up::views(now),
            images: HashMap::new(),
            live: true,
            made: 0,
            asked: HashMap::new(),
            resets: 0,
            theme: (0, [None, None]),
            form: (0, String::new()),
            typed: HashMap::new(),
            newer: 0,
            taps: Vec::new(),
        }
    }

    /// As it started, but for the build, so the app isn't sent back to an
    /// older one.
    pub fn start_again(&mut self) {
        let (resets, newer) = (self.resets + 1, self.newer);
        *self = Made {
            resets,
            newer,
            ..Made::new()
        };
    }

    // ── What the app is sent ────────────────────────────────────────────────

    pub fn welcome(&self) -> Welcome {
        let actions = making::phones_actions();
        Welcome {
            run: "preview".into(),
            parts: vec![
                PartKind::Tabs,
                PartKind::Panes,
                PartKind::Prompts,
                PartKind::Conversation,
                PartKind::Prs,
                PartKind::Tickets,
                PartKind::Notes,
                PartKind::Views,
                PartKind::Actions,
            ],
            views: self.views.iter().map(|v| v.id.clone()).collect(),
            actions: actions.into_iter().map(|a| a.name).collect(),
            options: Vec::new(),
            claude_panes_only: true,
            listed_places_only: true,
        }
    }

    /// A part whole, none for one a phone isn't sent or whose tab has gone.
    pub fn held(&self, part: &Part) -> Option<Holds> {
        let now = util::now_ms();
        Some(match part {
            Part::Tabs => made_up::tabs_held(&self.tabs, now),
            Part::Panes => Holds::Panes {
                panes: made_up::panes_held(&self.tabs),
            },
            Part::Prompts => Holds::Prompts {
                prompts: self.tabs.iter().filter_map(|t| t.prompt.clone()).collect(),
            },
            Part::Conversation { pane } => {
                let tab = self.tabs.iter().find(|t| t.pane.0 == pane.0)?;
                let (messages, from, earlier) = tab.window(None);
                Holds::Conversation {
                    conversation: is::Conversation {
                        pane: pane.clone(),
                        id: pane.0.to_string(),
                        file: None,
                        messages,
                        from,
                        earlier,
                        shows_pictures: true,
                    },
                }
            }
            Part::Prs => Holds::Prs {
                prs: made_up::prs().into_iter().map(|w| w.pr).collect(),
            },
            Part::Tickets => Holds::Tickets {
                tickets: made_up::tickets().into_iter().map(|w| w.ticket).collect(),
            },
            Part::Notes => Holds::Notes {
                notes: made_up::notes().into_iter().map(|w| w.note).collect(),
            },
            Part::Views => Holds::Views {
                views: self.views.clone(),
            },
            Part::Actions => Holds::Actions {
                actions: making::phones_actions(),
            },
            _ => return None,
        })
    }

    // ── What the app says ───────────────────────────────────────────────────

    /// The answer to what the app says, and the tab that replies later. The
    /// parts followed are the stream's to keep.
    pub fn answer(&mut self, message: FrontendMessage) -> Option<(ServerMessage, Option<PaneId>)> {
        let (request, ran) = match message {
            FrontendMessage::Ask { request, wanted } => {
                let reply = self
                    .reply_to(&wanted)
                    .unwrap_or_else(|why| Reply::Refused { why });
                return Some((ServerMessage::Reply { request, reply }, None));
            }
            FrontendMessage::Run(run) => (run.request.clone(), self.run(&run)),
            FrontendMessage::Answer {
                request,
                question,
                answer,
            } => {
                let run = self.asked.remove(&question.0);
                let is_yes = answer
                    == Answer::Choice {
                        value: "yes".into(),
                    };
                let ran = match run {
                    None => Err("That question has gone.".to_string()),
                    Some(run) if is_yes => self.ran_option(&run).map(|d| (Outcome::Done(d), None)),
                    Some(_) => Ok((Outcome::Done(Done::default()), None)),
                };
                (request, ran)
            }
            _ => return None,
        };
        let (outcome, replies) = ran.unwrap_or_else(|why| (Outcome::Refused { why }, None));
        Some((ServerMessage::Outcome { request, outcome }, replies))
    }

    pub fn reply_to(&self, wanted: &Wanted) -> Result<Reply, String> {
        let gone = "It isn't there any more.";
        Ok(match wanted {
            Wanted::Earlier { pane, before } => {
                let tab = self.tabs.iter().find(|t| t.pane.0 == pane.0);
                let (messages, from, earlier) = tab.ok_or(NO_TAB)?.window(Some(*before));
                Reply::Earlier {
                    pane: pane.clone(),
                    messages,
                    from,
                    earlier,
                }
            }
            Wanted::Pr { pr } => Reply::Pr {
                pr: made_up::prs()
                    .into_iter()
                    .find(|w| w.pr.id == *pr)
                    .map(Box::new)
                    .ok_or(gone)?,
            },
            Wanted::Ticket { ticket } => Reply::Ticket {
                ticket: made_up::tickets()
                    .into_iter()
                    .find(|w| w.ticket.id == *ticket)
                    .map(Box::new)
                    .ok_or(gone)?,
            },
            Wanted::Note { note } => Reply::Note {
                note: made_up::notes()
                    .into_iter()
                    .find(|w| w.note.id == *note)
                    .ok_or(gone)?,
            },
            Wanted::Picture { picture } => {
                let (bytes, media) = match self.images.get(&picture.0) {
                    Some(bytes) => (bytes.clone(), images::content_type(&picture.0)),
                    None => {
                        let svg = made_up::image(&picture.0).ok_or(gone)?;
                        (svg.into_bytes(), "image/svg+xml")
                    }
                };
                Reply::Picture {
                    picture: picture.clone(),
                    media: media.into(),
                    data: STANDARD.encode(bytes),
                }
            }
            Wanted::Offers { on } => Reply::Offers {
                offers: self.offers(on)?,
            },
            Wanted::History { .. }
            | Wanted::CheckLog { .. }
            | Wanted::Process { .. }
            | Wanted::LastScreen { .. }
            | Wanted::SlackThread { .. }
            | Wanted::Notice { .. } => {
                return Err("The phone isn't sent that.".into());
            }
        })
    }

    fn offers(&self, on: &Target) -> Result<Vec<Offer>, String> {
        let (kind, here) = match on {
            Target::Nothing => (Kind::Nothing, None),
            Target::Tab { tab } => {
                let tab = self.tabs.iter().find(|t| t.pane.0 == tab.0);
                (Kind::Tab, tab.ok_or(NO_TAB)?.dir())
            }
            Target::View { .. } | Target::Item { .. } => return self.menu(on),
            _ => return Err("The preview offers nothing on that.".into()),
        };
        let actions = making::phones_actions().into_iter();
        let offers = actions.filter(|a| a.on == kind).map(|action| {
            let choices = match action.name.as_str() {
                names::REMIND => {
                    let times = remind::choices_at(&util::local_now()).into_iter();
                    let times = times.map(|(words, clock)| choice(words, words, clock));
                    Some(("when".to_string(), times.collect()))
                }
                names::NEW_CLAUDE => {
                    let places = made_up::places(here.as_deref()).into_iter();
                    let places = places.map(|p| choice(&p, &p, String::new()));
                    Some(("place".to_string(), places.collect()))
                }
                _ => None,
            };
            Offer {
                action: action.name,
                words: action.words,
                allowed: true,
                why_not: None,
                asks: false,
                choices: choices.into_iter().collect(),
            }
        });
        Ok(offers.collect())
    }

    /// The options of a view's own menu, or of an item's.
    fn menu(&self, on: &Target) -> Result<Vec<Offer>, String> {
        let (Target::View { view } | Target::Item { view, .. }) = on else {
            return Err(GONE.into());
        };
        let view = self.views.iter().find(|v| v.id == *view).ok_or(GONE)?;
        let Target::Item { item, .. } = on else {
            return Ok(view.offers.clone());
        };
        let mut items = view.groups.iter().flat_map(|g| &g.items);
        let item = items.find(|i| i.id == *item).ok_or(GONE)?;
        Ok(item.offers.clone())
    }

    fn run(&mut self, run: &Run) -> Result<(Outcome, Option<PaneId>), String> {
        if matches!(run.on, Target::View { .. } | Target::Item { .. }) {
            let offer = self.meant(run)?;
            if offer.asks {
                return Ok((self.ask_first(run, &offer), None));
            }
            return self.ran_option(run).map(|d| (Outcome::Done(d), None));
        }
        let ran = match &run.on {
            Target::Nothing => self.open_place(run, None),
            Target::Tab { tab } => self.run_on_tab(run, PaneId(tab.0)),
            Target::Pane { pane } => self.run_on_pane(run, PaneId(pane.0)),
            Target::Prompt { prompt } => self.run_on_prompt(run, prompt),
            // Nothing made up changes as it is read again.
            Target::Pr { .. } | Target::Ticket { .. } => Ok((Done::default(), None)),
            _ => Err("The phone can't run that.".into()),
        };
        ran.map(|(done, replies)| (Outcome::Done(done), replies))
    }

    // ── Mission control's options ───────────────────────────────────────────

    /// The option of a menu a run names, by its action and what tells it
    /// from another of that name.
    fn meant(&self, run: &Run) -> Result<Offer, String> {
        let is_it = |offer: &Offer| {
            let is_given = |(need, choices): (&String, &Vec<Choice>)| {
                let given = given(run, need).first();
                given.is_none_or(|given| choices.iter().any(|c| c.value == *given))
            };
            offer.action == run.action && offer.choices.iter().all(is_given)
        };
        let offers = self.menu(&run.on)?;
        Ok(offers.into_iter().find(is_it).ok_or(GONE)?)
    }

    fn ask_first(&mut self, run: &Run, offer: &Offer) -> Outcome {
        self.made += 1;
        self.asked.insert(self.made, run.clone());
        let choices = vec![
            choice("no", "No", String::new()),
            choice("yes", "Yes", String::new()),
        ];
        Outcome::Asks {
            question: Question {
                id: QuestionId(self.made),
                words: made_up::question_of(offer),
                list: Vec::new(),
                about: run.on.clone(),
                takes: Asked::Choices { choices },
                yes: Some("yes".into()),
                ends: false,
            },
        }
    }

    /// An option run: the tab it goes to, the link it opens or the text it
    /// copies for the app to do; one that takes its item away takes it out
    /// of its view, and any other only says it ran.
    fn ran_option(&mut self, run: &Run) -> Result<Done, String> {
        let offer = self.meant(run)?;
        let value = |need: &str| {
            let choices = offer.choices.get(need)?;
            choices.first().map(|c| c.value.clone())
        };
        Ok(match offer.action.as_str() {
            "go-to-tab" => {
                let pane = value("tab").and_then(|t| t.parse().ok()).ok_or(GONE)?;
                Done {
                    go: Some(Go::Pane {
                        pane: wire::PaneId(pane),
                    }),
                    ..Done::default()
                }
            }
            "open-link" => Done {
                open: value("link"),
                ..Done::default()
            },
            "copy" => Done {
                copy: value("text"),
                ..Done::default()
            },
            action @ (names::PAUSE_AUTOPILOT | names::RESUME_AUTOPILOT) => {
                let pauses = action == names::PAUSE_AUTOPILOT;
                self.pilot(pauses);
                done(if pauses { "Paused" } else { "Resumed" })
            }
            action => {
                if matches!(action, "leave-merge-queue" | "dismiss") {
                    self.take_out(&run.on);
                }
                done(format!("{}: done (made up)", offer.words))
            }
        })
    }

    fn take_out(&mut self, on: &Target) {
        let Target::Item { view, item } = on else {
            return;
        };
        let view = self.views.iter_mut().find(|v| v.id == *view);
        for group in view.into_iter().flat_map(|v| &mut v.groups) {
            group.items.retain(|i| i.id != *item);
        }
    }

    fn autopilot(&mut self) -> Option<&mut is::View> {
        let is_it = |v: &&mut is::View| matches!(v.holds, Some(is::ViewHolds::Autopilot { .. }));
        self.views.iter_mut().find(is_it)
    }

    /// The Autopilot view's run paused or resumed (board 200): its card
    /// and its Pause or Resume as the server would then send them, at its
    /// limit still when it was.
    fn pilot(&mut self, paused: bool) {
        let Some(view) = self.autopilot() else {
            return;
        };
        let was_limited = matches!(
            &view.holds,
            Some(is::ViewHolds::Autopilot { run: Some(run) })
                if run.spend_limit.is_some_and(|limit| run.spent >= limit)
        );
        view.holds = Some(is::ViewHolds::Autopilot {
            run: making::run_of(&made_up::autopilot_run(util::now_ms(), paused)),
        });
        view.offers = vec![made_up::pilot_offer(paused)];
        if was_limited {
            self.reach_limit();
        }
    }

    /// Autopilot at its spend limit, which nothing in its menu starts again.
    pub fn reach_limit(&mut self) {
        let Some(view) = self.autopilot() else {
            return;
        };
        if let Some(is::ViewHolds::Autopilot { run: Some(run) }) = &mut view.holds {
            run.spent = run.spend_limit.unwrap_or(run.spent);
            run.done_by = String::new();
        }
        view.offers = Vec::new();
    }

    // ── A tab, its Claude and its prompt ────────────────────────────────────

    pub fn tab(&mut self, pane: PaneId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|t| t.pane == pane)
    }

    fn run_on_tab(&mut self, run: &Run, pane: PaneId) -> Ran {
        let tab = self.tab(pane).ok_or(NO_TAB)?;
        let number = tab.number;
        let words = match run.action.as_str() {
            names::MARK_SEEN => {
                if tab.state == TabState::Done {
                    set_state(tab, TabState::Idle, None);
                }
                return Ok((Done::default(), None));
            }
            action @ (names::FLAG | names::UNFLAG) => {
                tab.is_flagged = action == names::FLAG;
                return Ok((Done::default(), None));
            }
            names::REMIND => {
                let when = one(run, "when");
                // Read as the workspace reads it, and refused in its words.
                let at = remind::when(when, &util::local_now())
                    .ok_or_else(|| format!("\"{when}\" {}", remind::NOT_A_TIME))?;
                tab.reminder = Some((at, one(run, "words").to_string()));
                format!("Reminder for tab {number} at {}", remind::said(at))
            }
            names::CLEAR_REMINDER => {
                tab.reminder = None;
                format!("Cleared the reminder for tab {number}")
            }
            names::CLOSE_TAB => {
                self.tabs.retain(|t| t.pane != pane);
                format!("Closed tab {number}")
            }
            names::NEW_CLAUDE => return self.open_place(run, Some(pane)),
            _ => return Err("The phone can't run that on a tab.".into()),
        };
        Ok((done(words), None))
    }

    /// A made-up tab opened in a place listed, working on the prompt given,
    /// as the computer would open one; a place not listed refused as there.
    fn open_place(&mut self, run: &Run, from: Option<PaneId>) -> Ran {
        if run.action != names::NEW_CLAUDE {
            return Err("The phone can't run that.".into());
        }
        let here = from.and_then(|pane| self.tab(pane)?.dir());
        let (place, prompt) = (one(run, "place"), one(run, "words"));
        if !made_up::places(here.as_deref()).iter().any(|p| p == place) {
            return Err(format!(
                "{place} isn't among the places to start a Claude in, so nothing started."
            ));
        }
        let pane = PaneId(self.tabs.iter().map(|t| t.pane.0).max().unwrap_or(0) + 1);
        let number = self.tabs.iter().map(|t| t.number).max().unwrap_or(0) + 1;
        let repo = made_up::repo_of(place);
        let tab = made_up::opened_tab(pane, number, repo, prompt, util::now_ms());
        self.tabs.push(tab);
        let went = Done {
            go: Some(Go::Tab {
                tab: wire::TabId(pane.0),
            }),
            ..done(format!("Opened it in {place}."))
        };
        Ok((went, (!prompt.is_empty()).then_some(pane)))
    }

    fn run_on_pane(&mut self, run: &Run, pane: PaneId) -> Ran {
        let pictures = given(run, "pictures");
        let is_missing_one = !pictures.iter().all(|p| self.images.contains_key(p));
        let words = one(run, "words");
        let tab = self.tab(pane).ok_or(NO_TAB)?;
        match run.action.as_str() {
            names::STOP if tab.state != TabState::Working => {
                Err("its Claude isn't working".into())
            }
            names::STOP => {
                set_state(tab, TabState::Idle, None);
                Ok((done(format!("Stopped tab {}", tab.number)), None))
            }
            names::MESSAGE if tab.prompt.is_some() => {
                Err("its Claude is showing a prompt: answer that first".into())
            }
            // The form only its screen shows, refused as the server refuses it.
            names::MESSAGE if tab.asks_unread => Err(
                "its Claude is showing a prompt the phone can't read: answer it at the computer or on the tab's screen"
                    .into(),
            ),
            names::MESSAGE if words.is_empty() && pictures.is_empty() => {
                Err("nothing to send".into())
            }
            names::MESSAGE if is_missing_one => Err("One of its pictures is gone.".into()),
            names::MESSAGE => {
                let titled = pictures.iter().map(|id| is::Picture {
                    id: wire::PictureId(id.clone()),
                    title: String::new(),
                });
                tab.say(is::Said {
                    pictures: titled.collect(),
                    ..made_up::said(Who::You, words, util::now_ms())
                });
                set_state(tab, TabState::Working, Some("Reading your message"));
                Ok((done(format!("Sent \"{words}\"")), Some(pane)))
            }
            _ => Err("The phone can't run that on a pane.".into()),
        }
    }

    /// An option pressed, the ticked ones submitted, or words of your own,
    /// on the question the app showed; as the real server, one no longer
    /// showing is refused.
    fn run_on_prompt(&mut self, run: &Run, id: &wire::PromptId) -> Ran {
        let is_its = |t: &&mut Tab| t.prompt.as_ref().is_some_and(|p| p.id == *id);
        let tab = self.tabs.iter_mut().find(is_its).ok_or(NO_PROMPT)?;
        let pane = tab.pane;
        let prompt = tab.prompt.as_mut().ok_or(NO_PROMPT)?;
        let step = one(run, "step");
        let (chosen, own) = (one(run, "choice"), one(run, "words"));
        if !prompt.steps.is_empty() {
            return self.theme_answer(pane, chosen, step);
        }
        if !step.is_empty() {
            return Err("It is a single question.".into());
        }
        let number = chosen.parse::<u32>().ok();
        let takes_several = prompt.several;
        let words = if !own.is_empty() {
            prompt
                .words
                .ok_or("That prompt takes no words of your own.")?;
            own.to_string()
        } else if chosen == "submit" && takes_several {
            let ticked = prompt.options.iter().filter(|o| is_ticked(o));
            let ticked: Vec<&str> = ticked.map(|o| o.words.as_str()).collect();
            ticked.join(", ")
        } else {
            let mut options = prompt.options.iter_mut();
            let option = options.find(|o| Some(o.number) == number);
            let option = option.ok_or("no such option")?;
            if prompt.words == number {
                return Err("type your own answer".into());
            }
            if takes_several {
                let ticked = !is_ticked(option);
                option.ticked = Some(ticked);
                let verb = if ticked { "Ticked" } else { "Unticked" };
                return Ok((done(format!("{verb} {}", option.words)), None));
            }
            option.words.clone()
        };
        Ok(answered(tab, &words))
    }

    /// An answer or a step on the two-question tab, as Claude Code takes
    /// them: an option answers the question shown and moves on to the next
    /// step, a step moves as ← and → do, and on Submit's step Submit
    /// answers sends every answer while Cancel turns the questions down.
    fn theme_answer(&mut self, pane: PaneId, chosen: &str, step: &str) -> Ran {
        let questions = made_up::THEME_QUESTIONS.iter();
        let names: Vec<&str> = questions
            .map(|(name, ..)| *name)
            .chain(["Submit"])
            .collect();
        let (mut shown, mut answers) = self.theme;
        let submit = names.len() - 1;
        let words = if !step.is_empty() {
            shown = match step {
                "back" if shown > 0 => shown - 1,
                "forward" if shown < submit => shown + 1,
                "back" | "forward" => return Err("no step that way".into()),
                name => names
                    .iter()
                    .position(|s| *s == name)
                    .ok_or("no such step")?,
            };
            format!("Stepped to {}", names[shown])
        } else if shown == submit {
            let words = match chosen {
                "1" => made_up::THEME_QUESTIONS
                    .iter()
                    .zip(answers)
                    .filter_map(|((_, _, labels), a)| labels.get(a? as usize - 1).copied())
                    .collect::<Vec<_>>()
                    .join(", "),
                "2" => "Not now".to_string(),
                _ => return Err("no such option".into()),
            };
            self.theme = (0, [None, None]);
            return Ok(answered(self.tab(pane).ok_or(NO_TAB)?, &words));
        } else {
            let labels = made_up::THEME_QUESTIONS[shown].2;
            let number = chosen.parse::<u32>().ok();
            let number = number.filter(|n| (1..=labels.len()).contains(&(*n as usize)));
            let number = number.ok_or("the preview takes one of its options here")?;
            answers[shown] = Some(number);
            shown += 1;
            format!("Chose {number}. {}", labels[number as usize - 1])
        };
        self.theme = (shown, answers);
        let tab = self.tab(pane).ok_or(NO_TAB)?;
        tab.prompt = Some(made_up::theme_prompt(pane, shown, answers));
        Ok((done(words), None))
    }

    // ── A picture sent, and a tab's screen ──────────────────────────────────

    /// An image the app sent, kept in memory under a name made here.
    pub fn keep_image(&mut self, bytes: &[u8]) -> Result<String, String> {
        let kind = images::kind(bytes).ok_or("only a PNG, JPEG, GIF or WebP is taken")?;
        self.made += 1;
        let name = format!("preview-{}.{kind}", self.made);
        self.images.insert(name.clone(), bytes.to_vec());
        Ok(name)
    }

    /// A made-up tab's screen as `claude-screen` draws one: the form the app
    /// can't read on the tab waiting on it, else Claude Code's prompt box.
    pub fn screen(&self, pane: PaneId) -> Option<Value> {
        let tab = self.tabs.iter().find(|t| t.pane == pane)?;
        let typed = self.typed.get(&pane).map_or("", String::as_str);
        Some(match is_on_form(tab) {
            true => made_up::form_screen(self.form.0, &self.form.1),
            false => made_up::box_screen(&tab.name, typed),
        })
    }

    /// Keys pressed in a tab's made-up screen: on the form, ↑ and ↓ move
    /// between its places, what is typed goes in its note, Enter sends it
    /// and Esc or Ctrl-C cancels it, each a turn of yours; elsewhere what is
    /// typed goes in the prompt box, which Enter sends. Any other key does
    /// nothing, as a key the form has no use for does nothing there. Whether
    /// they answered it, so a reply follows.
    pub fn keys(&mut self, pane: PaneId, names: &[String], text: &str) -> Option<bool> {
        if !is_on_form(self.tab(pane)?) {
            let typed = self.typed.entry(pane).or_default();
            typed.push_str(text);
            if typed.is_empty() || !names.iter().any(|key| key == "Enter") {
                return Some(false);
            }
            let message = std::mem::take(typed);
            let tab = self.tab(pane)?;
            say(tab, Who::You, &message);
            set_state(tab, TabState::Working, Some("Reading your message"));
            return Some(true);
        }
        self.form.1.push_str(text);
        let last = made_up::FORM_PLACES.len() - 1;
        for key in names {
            match key.as_str() {
                "Up" => self.form.0 = self.form.0.saturating_sub(1),
                "Down" => self.form.0 = (self.form.0 + 1).min(last),
                "Enter" => {
                    let place = made_up::FORM_PLACES[self.form.0];
                    let note = std::mem::take(&mut self.form.1);
                    let note = Some(note).filter(|n| !n.is_empty());
                    let note = note.map(|n| format!(": {n}")).unwrap_or_default();
                    let tab = self.tab(pane)?;
                    say(tab, Who::You, &format!("Chose {place}{note}"));
                    set_state(tab, TabState::Working, Some("Deploying the preview build"));
                    return Some(true);
                }
                "Escape" | "C-c" => {
                    self.form = (0, String::new());
                    let tab = self.tab(pane)?;
                    say(tab, Who::You, "Canceled the form");
                    set_state(tab, TabState::Idle, None);
                    return Some(false);
                }
                _ => {}
            }
        }
        Some(false)
    }

    /// Text the screen view's field sends: typed, then Enter, but on the
    /// form, where Enter would choose the place highlighted, as the server
    /// holds it back at a menu.
    pub fn send_typed(&mut self, pane: PaneId, text: &str) -> Option<bool> {
        let submits = !is_on_form(self.tab(pane)?);
        let enter = submits.then(|| "Enter".to_string());
        self.keys(pane, enter.as_slice(), text)
    }

    // ── What happens by itself ──────────────────────────────────────────────

    /// The first tab that needs nothing of you starting to wait on a
    /// question: its number, none when every tab needs you already.
    pub fn start_waiting(&mut self) -> Option<usize> {
        let needs_you = |t: &Tab| matches!(t.state, TabState::Waiting | TabState::Done);
        let tab = self.tabs.iter_mut().find(|t| !needs_you(t))?;
        self.made += 1;
        set_state(tab, TabState::Waiting, Some("AskUserQuestion"));
        tab.prompt = Some(made_up::new_prompt(tab.pane, self.made));
        Some(tab.number)
    }

    /// The first working tab, whose reply can come.
    pub fn first_working(&self) -> Option<(PaneId, usize)> {
        let tab = self.tabs.iter().find(|t| is_working(t))?;
        Some((tab.pane, tab.number))
    }

    /// A tab's Claude finishing its turn, if it is working.
    pub fn reply(&mut self, pane: PaneId) -> bool {
        let Some(tab) = self.tab(pane).filter(|t| is_working(t)) else {
            return false;
        };
        say(tab, Who::Claude, made_up::REPLY);
        set_state(tab, TabState::Done, None);
        true
    }

    /// A name for an app's stream.
    pub fn name_of_stream(&mut self) -> String {
        self.made += 1;
        format!("preview-{}", self.made)
    }

    /// The panes of the tabs, in the list's order.
    pub fn panes(&self) -> Vec<u32> {
        self.tabs.iter().map(|t| t.pane.0).collect()
    }
}

fn is_working(tab: &Tab) -> bool {
    matches!(tab.state, TabState::Working | TabState::Background)
}

fn is_on_form(tab: &Tab) -> bool {
    tab.pane.0 == made_up::FORM && tab.state == TabState::Waiting
}

fn say(tab: &mut Tab, who: Who, text: &str) {
    tab.say(made_up::said(who, text, util::now_ms()));
}

/// A tab's question answered with `words`: a turn of yours, its Claude
/// working again.
fn answered(tab: &mut Tab, words: &str) -> (Done, Option<PaneId>) {
    say(tab, Who::You, words);
    let carrying_on = Some("Carrying on after your answer");
    set_state(tab, TabState::Working, carrying_on);
    (done(format!("Answered \"{words}\"")), Some(tab.pane))
}

/// A tab in `state` from now on, asking nothing.
fn set_state(tab: &mut Tab, state: TabState, wait: Option<&str>) {
    tab.state = state;
    tab.wait = wait.map(str::to_string);
    tab.since = util::now_ms() / 1000;
    tab.doing = None;
    tab.prompt = None;
    tab.asks_unread = false;
}

#[cfg(test)]
mod tests {
    use super::*;
    use switchboard_protocol::RequestId;

    fn run(action: &str, on: Target, given: &[(&str, &str)]) -> FrontendMessage {
        let given = given.iter();
        FrontendMessage::Run(Run {
            request: RequestId(1),
            action: action.into(),
            on,
            given: given
                .map(|(need, value)| (need.to_string(), vec![value.to_string()]))
                .collect(),
        })
    }

    fn outcome(made: &mut Made, message: FrontendMessage) -> Outcome {
        match made.answer(message) {
            Some((ServerMessage::Outcome { outcome, .. }, _)) => outcome,
            other => panic!("{other:?}"),
        }
    }

    /// What was said of it done, or why it wasn't.
    fn said(outcome: Outcome) -> String {
        match outcome {
            Outcome::Done(done) => done.say.unwrap_or_default(),
            Outcome::Refused { why } => why,
            other => panic!("{other:?}"),
        }
    }

    fn on_prompt(made: &mut Made, pane: PaneId, action: &str, need: &str, value: &str) -> String {
        let prompt = made.tab(pane).unwrap().prompt.clone().unwrap().id;
        let ran = run(action, Target::Prompt { prompt }, &[(need, value)]);
        said(outcome(made, ran))
    }

    #[test]
    fn the_two_question_tab_steps_answers_and_reviews_as_claude_code_does() {
        let mut made = Made::new();
        let pane = PaneId(made_up::STEPPED);
        let showing = |made: &mut Made| made.tab(pane).unwrap().prompt.clone().unwrap();
        assert_eq!(showing(&mut made).showing, Some(0));
        let step = |made: &mut Made, to: &str| on_prompt(made, pane, names::STEP, "step", to);
        let choose = |made: &mut Made, n: &str| on_prompt(made, pane, names::ANSWER, "choice", n);
        assert_eq!(step(&mut made, "back"), "no step that way");
        assert_eq!(choose(&mut made, "2"), "Chose 2. Cool");
        assert_eq!(showing(&mut made).showing, Some(1), "an answer moves on");
        step(&mut made, "Colors");
        let prompt = showing(&mut made);
        let given = Some(is::PromptPlace::Option { number: 2 });
        assert_eq!(prompt.on, given, "the answer given");
        assert!(prompt.steps[0].answered);
        choose(&mut made, "2");
        choose(&mut made, "1");
        let review = showing(&mut made).answers;
        assert_eq!(review[1].answer.as_deref(), Some("Compact"));
        assert_eq!(choose(&mut made, "1"), "Answered \"Cool, Compact\"");
        assert_eq!(made.tab(pane).unwrap().state, TabState::Working);
    }

    #[test]
    fn a_working_tab_replies_and_finishes() {
        let mut made = Made::new();
        let pane = PaneId(16);
        assert_eq!(made.tab(pane).unwrap().state, TabState::Working);
        assert!(made.reply(pane));
        let tab = made.tab(pane).unwrap();
        assert_eq!(tab.state, TabState::Done);
        let reply = tab.turn.as_ref().unwrap().reply.as_deref();
        assert_eq!(reply, Some(made_up::REPLY));
        assert!(!made.reply(pane), "a finished tab replies no more");
    }

    #[test]
    fn the_forms_screen_is_answered_with_its_keys() {
        let mut made = Made::new();
        let pane = PaneId(made_up::FORM);
        let keys = |k: &[&str]| k.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let tab = made.tab(pane).unwrap();
        assert!(
            tab.asks_unread && tab.prompt.is_none(),
            "a form the app can't read"
        );
        let downs = keys(&["Down", "Down", "Down"]);
        assert_eq!(made.keys(pane, &downs, ""), Some(false));
        assert_eq!(made.form.0, 2, "held at the last place");
        made.keys(pane, &keys(&["Up"]), "");
        made.keys(pane, &[], "soon");
        assert_eq!(made.keys(pane, &keys(&["Enter"]), ""), Some(true));
        let tab = made.tab(pane).unwrap();
        assert_eq!(tab.state, TabState::Working);
        assert_eq!(tab.turn.as_ref().unwrap().prompt, "Chose production: soon");
    }

    #[test]
    fn text_sent_on_a_screen_is_submitted_but_on_the_form() {
        let mut made = Made::new();
        let form = PaneId(made_up::FORM);
        assert_eq!(made.send_typed(form, "soon"), Some(false), "no Enter");
        assert!(made.tab(form).unwrap().asks_unread);
        let pane = made.tabs.iter().find(|t| t.pane != form).unwrap().pane;
        assert_eq!(made.send_typed(pane, "2"), Some(true));
        let tab = made.tab(pane).unwrap();
        assert_eq!(tab.turn.as_ref().unwrap().prompt, "2");
        assert_eq!(made.typed[&pane], "", "nothing left in its box");
    }

    #[test]
    fn a_claude_starts_only_in_a_place_listed() {
        let mut made = Made::new();
        let before = made.panes().len();
        let elsewhere = run(names::NEW_CLAUDE, Target::Nothing, &[("place", "~/secret")]);
        let why = said(outcome(&mut made, elsewhere));
        assert!(why.contains("isn't among the places"), "{why}");
        assert_eq!(made.panes().len(), before);
        let listed = [("place", "~/code/web"), ("words", "Fix the footer")];
        let Outcome::Done(done) =
            outcome(&mut made, run(names::NEW_CLAUDE, Target::Nothing, &listed))
        else {
            panic!("it opened");
        };
        let opened = *made.panes().iter().max().unwrap();
        let tab = wire::TabId(opened);
        assert_eq!(done.go, Some(Go::Tab { tab }));
        assert!(made.reply(PaneId(opened)), "it works on what it was given");
    }

    /// Taking a PR out of the merge queue asks first, and only a yes does it.
    #[test]
    fn an_option_that_asks_runs_on_a_yes() {
        let mut made = Made::new();
        let on = Target::Item {
            view: wire::ViewId("landing".into()),
            item: wire::ItemId("q93".into()),
        };
        for (value, is_there) in [("no", true), ("yes", false)] {
            let leave = run("leave-merge-queue", on.clone(), &[]);
            let Outcome::Asks { question } = outcome(&mut made, leave) else {
                panic!("it asks");
            };
            let answer = FrontendMessage::Answer {
                request: RequestId(2),
                question: question.id,
                answer: Answer::Choice {
                    value: value.into(),
                },
            };
            outcome(&mut made, answer);
            assert_eq!(made.menu(&on).is_ok(), is_there, "{value}");
        }
    }
}

//! The tabs, the panes and what their Claudes ask, as the protocol gives
//! them: from the sidebar's own model, so every frontend files a tab as the
//! sidebar does.
//! A state is sent by its name, never as the mark or the color drawn for it.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::time::{Duration, Instant};

use switchboard_protocol as wire;
use switchboard_protocol::action::Choice;
use switchboard_protocol::state as is;

use super::limits::Audience;
use super::{Frontends, FrontendsEvent};
use crate::agent::screen::{self, Cursor, Dialog};
use crate::mux::part::Ctx;
use crate::mux::server::{Event, Server};
use crate::mux::{PaneId, TabId};
use crate::remote::looks::Look;
use crate::settings::{self, Key};
use crate::sidebar::TabState;
use crate::sidebar::model::{self, Rules, Stage, TabModel};
use crate::sidebar::text::Badge;
use crate::tabs::color::{Shade, Step, Wears};
use crate::tickets::Ticket;
use crate::ui::palette;

/// How often the apps in panes are asked for their commands.
const APPS_EVERY: Duration = Duration::from_secs(2);

/// What several parts are worked out from, read once each time they are.
#[derive(Default)]
pub(super) struct Now {
    listed: Option<Rc<Listed>>,
    tickets: HashMap<(Audience, TabId), Option<Ticket>>,
}

pub(super) struct Listed {
    pub rules: Rules,
    /// Every tab in the sidebar's order, under its group.
    pub tabs: Vec<(Stage, TabModel)>,
    /// The dialogs from before a session starts, by pane.
    dialogs: HashMap<PaneId, Dialog>,
}

impl Now {
    pub fn listed(&mut self, server: &Server) -> Rc<Listed> {
        self.listed
            .get_or_insert_with(|| Rc::new(server.frontends_tabs()))
            .clone()
    }

    /// The ticket a tab is on, which is read from files.
    pub fn ticket(&mut self, server: &Server, audience: Audience, tab: TabId) -> Option<Ticket> {
        self.tickets
            .entry((audience, tab))
            .or_insert_with(|| server.ticket_of_tab(audience, tab))
            .clone()
    }
}

/// The commands the apps in panes last said they offer.
#[derive(Default)]
pub(super) struct AppsRead {
    commands: HashMap<PaneId, Vec<Choice>>,
    asked: Option<Instant>,
}

impl AppsRead {
    /// Whether they differ from the last.
    pub fn answered(&mut self, commands: HashMap<PaneId, Vec<Choice>>) -> bool {
        let differs = self.commands != commands;
        self.commands = commands;
        differs
    }

    /// What the app in one pane offers, asked for the palette.
    fn offered(&mut self, pane: PaneId, commands: Vec<Choice>) {
        self.commands.insert(pane, commands);
    }

    /// They as a new build takes them up.
    pub fn handed(&self) -> Vec<(PaneId, Vec<Choice>)> {
        let commands = self.commands.iter();
        commands.map(|(pane, c)| (*pane, c.clone())).collect()
    }

    pub fn of(&self, pane: PaneId) -> &[Choice] {
        self.commands.get(&pane).map_or(&[], Vec::as_slice)
    }
}

pub(super) fn tab_id(tab: TabId) -> wire::TabId {
    wire::TabId(tab.0)
}

pub(super) fn pane_id(pane: PaneId) -> wire::PaneId {
    wire::PaneId(pane.0)
}

/// A prompt's id: its pane and what it asks, so an answer never reaches
/// another pane's prompt of the same words, or the next one of its own.
pub(super) fn prompt_id(pane: PaneId, hash: &str) -> wire::PromptId {
    wire::PromptId(format!("{}:{hash}", pane.0))
}

/// The pane and the prompt an id names.
pub(super) fn prompt_named(id: &wire::PromptId) -> Option<(PaneId, String)> {
    let (pane, hash) = id.0.split_once(':')?;
    Some((PaneId(pane.parse().ok()?), hash.to_string()))
}

fn badge_of(badge: Badge) -> is::Badge {
    match badge {
        Badge::Waiting => is::Badge::Waiting,
        Badge::Done => is::Badge::Done,
        Badge::Working => is::Badge::Working,
        Badge::Background => is::Badge::Background,
        Badge::Review => is::Badge::Review,
        Badge::Ci => is::Badge::Ci,
        Badge::Queue => is::Badge::Queue,
        Badge::Deploy => is::Badge::Deploy,
        Badge::Scheduled => is::Badge::Scheduled,
        Badge::Monitor => is::Badge::Monitor,
        Badge::Idle => is::Badge::Idle,
        Badge::Queued => is::Badge::Queued,
        Badge::Merged => is::Badge::Merged,
        Badge::Landing => is::Badge::Landing,
        Badge::Failing => is::Badge::Failing,
        Badge::Pinned => is::Badge::Flagged,
        Badge::Later => is::Badge::Later,
        Badge::Reminder => is::Badge::Reminder,
        Badge::Slot => is::Badge::Slot,
    }
}

fn color_of(wears: Wears) -> is::TabColor {
    match wears {
        Wears::Gray => is::TabColor::Gray,
        Wears::Tint { tint, shade } => is::TabColor::Hue {
            hue: u16::try_from(tint.hue).unwrap_or_default(),
            step: match tint.step {
                Step::Light => is::ColorStep::Light,
                Step::Deep => is::ColorStep::Deep,
            },
            shade: match shade {
                Shade::Soft => is::ColorShade::Soft,
                Shade::Vivid => is::ColorShade::Vivid,
            },
        },
    }
}

fn claude_of(state: TabState) -> is::ClaudeState {
    match state {
        TabState::Waiting => is::ClaudeState::Waiting,
        TabState::Done => is::ClaudeState::Done,
        TabState::Working => is::ClaudeState::Working,
        TabState::Background => is::ClaudeState::Background,
        TabState::Idle => is::ClaudeState::Idle,
    }
}

/// A prompt read off a pane's screen, as the protocol gives it.
fn prompt_of(pane: PaneId, found: &screen::Prompt, before_session: bool) -> is::Prompt {
    let count = |n: usize| u32::try_from(n).unwrap_or(u32::MAX);
    is::Prompt {
        id: prompt_id(pane, &screen::hash_of(found)),
        pane: pane_id(pane),
        before_session,
        question: found.question.clone(),
        options: found
            .options
            .iter()
            .map(|o| is::PromptOption {
                number: o.n,
                words: o.label.clone(),
                detail: o.detail.clone(),
                ticked: o.checked,
            })
            .collect(),
        on: found.cursor.map(|at| match at {
            Cursor::Option(number) => is::PromptPlace::Option { number },
            Cursor::Submit => is::PromptPlace::Submit,
        }),
        several: found.multi,
        more_in_pane: found.preview || found.cut,
        words: found.free,
        steps: found
            .steps
            .iter()
            .map(|s| is::Step {
                name: s.name.clone(),
                answered: s.answered,
                submits: s.submit,
            })
            .collect(),
        showing: found.shown.map(count),
        answers: found
            .review
            .iter()
            .map(|r| is::Given {
                question: r.question.clone(),
                answer: r.answer.clone(),
                step: r.step.map(count),
            })
            .collect(),
    }
}

/// What a tab is on beside what the sidebar's model of it says.
pub(crate) struct Beside {
    /// Whether what its Claude waits on was seen.
    pub is_wait_seen: bool,
    pub color: Option<is::TabColor>,
    pub directory: Option<String>,
    pub branch: Option<String>,
    pub pr: Option<wire::PrId>,
    pub ticket: Option<wire::TicketId>,
    pub note: Option<wire::NoteId>,
    pub panes: Vec<wire::PaneId>,
}

/// The tabs in the sidebar's groups and order, each with what it is on.
pub(crate) fn tabs_of(
    staged: Vec<&(Stage, TabModel)>,
    rules: &Rules,
    mut beside: impl FnMut(&TabModel) -> Beside,
) -> is::Holds {
    let mut groups: Vec<is::Group> = Vec::new();
    let mut places: HashMap<Stage, u32> = HashMap::new();
    let mut tabs = Vec::new();
    for (stage, tab) in staged {
        if !groups.iter().any(|g| g.key == stage.key()) {
            groups.push(is::Group {
                key: stage.key().to_string(),
                name: stage.title().to_string(),
            });
        }
        let place = places.entry(*stage).or_default();
        tabs.push(tab_of(*stage, *place, tab, rules, beside(tab)));
        *place += 1;
    }
    is::Holds::Tabs { groups, tabs }
}

fn tab_of(stage: Stage, place: u32, tab: &TabModel, rules: &Rules, beside: Beside) -> is::Tab {
    let says = model::doing_words(tab, rules);
    is::Tab {
        id: tab_id(tab.id),
        number: u32::try_from(tab.index).unwrap_or_default(),
        name: tab.name.clone(),
        session: tab.session.clone(),
        repository: tab
            .repo_dir
            .as_ref()
            .and_then(|d| d.file_name())
            .map(|n| n.to_string_lossy().into_owned()),
        repository_key: tab
            .repo_dir
            .as_ref()
            .map(|d| d.to_string_lossy().into_owned()),
        group: stage.key().to_string(),
        place,
        claude: claude_of(tab.state),
        since: tab.since.map(|s| s * 1000),
        badge: badge_of(model::badge_state(tab, rules)),
        color: beside.color,
        waits_on: tab.wait.clone(),
        doing: tab.doing.as_ref().map(|d| is::Doing {
            tool: d.tool.clone(),
            argument: d.arg.lines().next().unwrap_or_default().to_string(),
            since: d.since * 1000,
        }),
        // A tab waiting on another says which first, as its sidebar
        // row does.
        says: if model::waiting(tab, rules) {
            format!("{} · {says}", model::after_words(tab))
        } else {
            says
        },
        last_turn: tab.turn.as_ref().and_then(|t| {
            Some(is::Turn {
                prompt: t.prompt.clone(),
                reply: t.reply.clone(),
                at: t.at?,
            })
        }),
        seen: match tab.state {
            TabState::Done => false,
            TabState::Waiting => beside.is_wait_seen,
            _ => true,
        },
        flagged: tab.pinned,
        reminder: tab
            .remind_at
            .filter(|_| rules.reminders)
            .map(|at| is::Reminder {
                at: at * 1000,
                note: tab.remind_note.clone().unwrap_or_default(),
                due: model::reminder_due(tab, rules),
            }),
        directory: beside.directory,
        branch: beside.branch,
        pr: beside.pr,
        ticket: beside.ticket,
        note: beside.note,
        panes: beside.panes,
    }
}

/// Whether the pictures a Claude shows with `look` are for `audience`.
pub(super) fn shows_looks(audience: Audience) -> bool {
    audience == Audience::Full || settings::is_on(Key::PHONE_LOOK_PICTURES)
}

impl Server {
    /// The tabs as the sidebar files them, one on a dialog from before its
    /// session starts waiting on you, as the phone shows it.
    fn frontends_tabs(&self) -> Listed {
        let rules = Rules::now();
        let mut dialogs = HashMap::new();
        let tabs: Vec<TabModel> = self
            .sidebar_all_tabs()
            .into_iter()
            .map(|mut tab| {
                if let Some(pane) = tab.claude_pane
                    && let Some(dialog) = self.remote_dialog(pane)
                {
                    tab.state = TabState::Waiting;
                    dialogs.insert(pane, dialog);
                }
                tab
            })
            .collect();
        let tabs = crate::remote::drawer::staged(&tabs, &rules)
            .into_iter()
            .map(|(stage, tab)| (stage, tab.clone()))
            .collect();
        Listed {
            rules,
            tabs,
            dialogs,
        }
    }

    /// The tabs an audience sees: the phone, those running Claude.
    pub(super) fn tabs_seen(listed: &Listed, audience: Audience) -> Vec<&(Stage, TabModel)> {
        let tabs = listed.tabs.iter();
        tabs.filter(|(_, t)| audience == Audience::Full || t.claude_pane.is_some())
            .collect()
    }

    pub(super) fn tabs_part(&mut self, audience: Audience, now: &mut Now) -> is::Holds {
        let listed = now.listed(self);
        let seen = Self::tabs_seen(&listed, audience);
        tabs_of(seen, &listed.rules, |tab| {
            let ticket = now.ticket(self, audience, tab.id);
            self.tab_is_on(audience, tab, ticket)
        })
    }

    /// What a tab is on beside what the sidebar's model of it says.
    fn tab_is_on(&self, audience: Audience, tab: &TabModel, ticket: Option<Ticket>) -> Beside {
        let agent = tab.claude_pane.and_then(|p| self.agents.get(p));
        let directory = self.tab_path(tab.id);
        let pr = self.pr_of_tab(audience, tab.id);
        let panes = self.panes_of_tab(audience, tab).into_iter();
        Beside {
            is_wait_seen: agent.is_none_or(|a| a.wait_seen),
            color: self.tab_wears(tab.id).map(color_of),
            directory: directory.map(|d| d.to_string_lossy().into_owned()),
            branch: self.tab_branch(tab.id),
            pr: pr.map(|pr| wire::PrId(pr.key())),
            ticket: ticket.map(|t| wire::TicketId(t.arg())),
            note: self.note_of_tab(audience, tab.id).map(wire::NoteId),
            panes: panes.map(pane_id).collect(),
        }
    }

    fn panes_of_tab(&self, audience: Audience, tab: &TabModel) -> Vec<PaneId> {
        match audience {
            Audience::Full => self.tab_panes(tab.id),
            Audience::Phone => tab.claude_pane.into_iter().collect(),
        }
    }

    pub(super) fn panes_part(&mut self, audience: Audience, now: &mut Now) -> Vec<is::Pane> {
        let listed = now.listed(self);
        if audience == Audience::Full {
            self.apps_asked();
        }
        let mut panes = Vec::new();
        for (_, tab) in Self::tabs_seen(&listed, audience) {
            for pane in self.panes_of_tab(audience, tab) {
                panes.extend(self.pane_as_seen(audience, pane, tab, &listed));
            }
        }
        panes
    }

    fn pane_as_seen(
        &self,
        audience: Audience,
        pane: PaneId,
        tab: &TabModel,
        listed: &Listed,
    ) -> Option<is::Pane> {
        let slot = self.panes.get(&pane)?;
        let row = self.sidebar_row(pane);
        let prompt = self.prompt_in(pane, tab, listed).map(|p| p.id);
        let waits = tab.claude_pane == Some(pane)
            && (tab.state == TabState::Waiting || self.remote_asking(pane));
        let address = row
            .and_then(|r| r.session.as_ref()?.socket.as_ref())
            .map(|s| format!("uds:{s}"));
        Some(is::Pane {
            id: pane_id(pane),
            tab: tab_id(tab.id),
            program: match audience {
                // One of Switchboard's own views by what it is.
                Audience::Full => self.running_name(pane),
                Audience::Phone => None,
            }
            .or_else(|| slot.pane.foreground_command())
            .unwrap_or_default(),
            directory: self
                .pane_dir(pane)
                .map(|d| d.to_string_lossy().into_owned()),
            runs_claude: row.is_some_and(|r| r.claude),
            address,
            can_stop: self.remote_stoppable(pane).is_ok(),
            asks_unread: waits && prompt.is_none() && self.remote_unread(pane),
            prompt,
            page: self.page_in(pane),
            shown: self.shown_in_pane(audience, pane),
            commands: match audience {
                Audience::Full => self.part::<Frontends>().apps.of(pane).to_vec(),
                Audience::Phone => Vec::new(),
            },
        })
    }

    /// The address of the web page a pane shows.
    #[cfg(feature = "browser")]
    pub(super) fn page_in(&self, pane: PaneId) -> Option<String> {
        let tab = self.panes.get(&pane)?.tab;
        (crate::browser::serve::open_in(self, tab) == Some(pane))
            .then(|| self.page_of(tab))
            .flatten()
    }

    #[cfg(not(feature = "browser"))]
    pub(super) fn page_in(&self, _pane: PaneId) -> Option<String> {
        None
    }

    /// The pictures a pane's Claude showed in its conversation, none for the
    /// phone while Settings turns them off there.
    pub(super) fn looks_in(&self, audience: Audience, pane: PaneId) -> Vec<Look> {
        let file = self.sidebar_row(pane).and_then(|r| r.transcript.as_ref());
        let Some(file) = file.filter(|_| shows_looks(audience)) else {
            return Vec::new();
        };
        let shown = self.part::<crate::remote::shown::Shown>();
        shown.looks_in(pane, file).into_iter().cloned().collect()
    }

    fn shown_in_pane(&self, audience: Audience, pane: PaneId) -> Vec<is::Shown> {
        let looks = self.looks_in(audience, pane).into_iter();
        looks
            .map(|look| is::Shown {
                at: look.at,
                pictures: pictures(&look.images, &look.titles),
                before_after: look.before_after,
            })
            .collect()
    }

    /// What a pane's Claude asks, while it waits on you.
    fn prompt_in(&self, pane: PaneId, tab: &TabModel, listed: &Listed) -> Option<is::Prompt> {
        if tab.claude_pane != Some(pane) {
            return None;
        }
        if let Some(dialog) = listed.dialogs.get(&pane) {
            return Some(prompt_of(pane, &dialog.as_prompt(), true));
        }
        let waits = tab.state == TabState::Waiting || self.remote_asking(pane);
        let found = waits.then(|| self.remote_prompt_of(pane)).flatten()?;
        Some(prompt_of(pane, &found, false))
    }

    pub(super) fn prompts_part(&mut self, audience: Audience, now: &mut Now) -> Vec<is::Prompt> {
        let listed = now.listed(self);
        Self::tabs_seen(&listed, audience)
            .into_iter()
            .filter_map(|(_, tab)| self.prompt_in(tab.claude_pane?, tab, &listed))
            .collect()
    }

    /// The prompt an id names, while it still shows.
    pub(super) fn prompt_showing(&mut self, id: &wire::PromptId) -> Option<is::Prompt> {
        let mut now = Now::default();
        let prompts = self.prompts_part(Audience::Full, &mut now);
        prompts.into_iter().find(|p| p.id == *id)
    }

    /// The app with commands of its own in a pane, and its socket: Notes,
    /// the PR or ticket view, or the diff.
    pub(super) fn app_in(&self, pane: PaneId) -> Option<(palette::Front, std::path::PathBuf)> {
        let opts = &self.panes.get(&pane)?.opts;
        let is_marked = |mark: &str| opts.get(mark).is_some_and(|v| v == "1");
        if is_marked("@notes_pane") {
            let socket = crate::notes::serve::socket_of(pane);
            return Some((palette::Front::Notes, socket));
        }
        let socket = crate::views::follow::socket_for(&pane.to_string());
        if let Some(view) = crate::views::Views::view_of_pane(self, pane) {
            return Some((palette::Front::View(view), socket));
        }
        let in_place = opts.get(crate::diff::in_place::IN_PLACE);
        in_place
            .is_some_and(|tool| tool == crate::diff::serve::TOOL)
            .then_some((palette::Front::Diff, socket))
    }

    /// What the app in a pane answered the palette it offers, which a frontend
    /// that doesn't follow the panes runs it by.
    pub(in crate::mux) fn frontend_app_offers(
        &mut self,
        pane: PaneId,
        (app, front, _): &palette::Answered,
    ) {
        let commands = offered_by(*app, front);
        self.part_mut::<Frontends>().apps.offered(pane, commands);
    }

    /// Asks the apps in the panes what they offer, off the server's task.
    fn apps_asked(&mut self) {
        let apps = &self.part::<Frontends>().apps;
        let is_due = apps.asked.is_none_or(|at| at.elapsed() >= APPS_EVERY);
        if !is_due || tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let shown: HashSet<PaneId> = self.panes.keys().copied().collect();
        let apps: Vec<_> = shown
            .into_iter()
            .filter_map(|pane| Some((pane, self.app_in(pane)?)))
            .collect();
        let read = &mut self.part_mut::<Frontends>().apps;
        read.asked = Some(Instant::now());
        if apps.is_empty() {
            read.commands.clear();
            return;
        }
        let tx = self.tx.clone();
        tokio::task::spawn_blocking(move || {
            let commands = apps
                .into_iter()
                .filter_map(|(pane, (app, socket))| {
                    let (_, front, _) = palette::ask(app, &socket)?;
                    Some((pane, offered_by(app, &front)))
                })
                .collect();
            let _ = tx.send(Event::to::<Frontends>(FrontendsEvent::AppCommands(
                commands,
            )));
        });
    }
}

/// What an app offers, each command by the words it runs it by.
fn offered_by(app: palette::Front, front: &crate::notes::socket::InFront) -> Vec<Choice> {
    let words = |name: &str| match app {
        // A view names the offer; its manifest has the words for it.
        palette::Front::View(_) => crate::mux::part::commands()
            .find(|c| {
                crate::views::again::in_front_command(&c.name)
                    .is_some_and(|(a, offer)| palette::Front::View(a) == app && offer == name)
            })
            .map(|c| c.about.to_string()),
        _ => None,
    };
    front
        .commands
        .iter()
        .map(|c| Choice {
            value: c.name.clone(),
            words: words(&c.name).unwrap_or_else(|| c.name.clone()),
            detail: String::new(),
            group: Some(c.tag.clone()).filter(|t| !t.is_empty()),
        })
        .collect()
}

pub(super) fn pictures(names: &[String], titles: &[String]) -> Vec<is::Picture> {
    names
        .iter()
        .enumerate()
        .map(|(i, name)| is::Picture {
            id: wire::PictureId(name.clone()),
            title: titles.get(i).cloned().unwrap_or_default(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prompts_id_names_its_pane() {
        let id = prompt_id(PaneId(12), "9af3");
        assert_eq!(prompt_named(&id), Some((PaneId(12), "9af3".into())));
        assert_eq!(prompt_named(&wire::PromptId("9af3".into())), None);
    }
}

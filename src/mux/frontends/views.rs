//! Mission control's views, the notifications and the settings, as the
//! protocol gives them: the views from mission control's own
//! (`Server::mission_views`), grouped and counted as the phone lists them
//! (src/remote/views.rs), each item's state said by name.

use std::hash::{DefaultHasher, Hash, Hasher};

use serde_json::Value;
use switchboard_protocol as wire;
use switchboard_protocol::action::{Choice, Offer, Progress};
use switchboard_protocol::state as is;
use switchboard_protocol::state::{Holds, Part as Followed};

use super::held::SOURCES_ANSWER;
use super::limits::Audience;
use super::reopens;
use super::state::{Now, pane_id, prompt_id, prompt_named, tab_id};
use super::usage::{line_of, usage_of};
use super::{Frontends, FrontendsEvent};
use crate::autopilot::{issues, view as pilot_view};
use crate::items::{Item, State, Target};
use crate::mission::board_view::{PRS, TICKETS};
use crate::mission::choices::MenuFacts;
use crate::mission::history;
use crate::mission::landing_view::{self, told};
use crate::mission::settings_view;
use crate::mission::views::{self as mission_views, View};
use crate::mux::native::wire::Notice;
use crate::mux::part::Ctx;
use crate::mux::server::{Event, Server};
use crate::mux::{PaneId, TabId};
use crate::remote::views;
use crate::repos::Way;
use crate::settings::{self, Setting};
use crate::sidebar::history::Sidebar;
use crate::sidebar::serve::Notices;
use crate::sources::prboard;
use crate::sources::{self, tickets as linear};
use crate::tabs::prs::TabPr;
use crate::tickets::{self, Ticket};
use crate::usage::resources::told as resources;
use crate::usage::serve::ViewKind;

/// How often the views nobody may have open are read for a frontend.
const MINUTE: std::time::Duration = std::time::Duration::from_secs(60);

/// What your own files' settings are listed under.
const YOUR_FILES: &str = "Your files";

const SETTINGS_LINE: &str = "settings.json keeps only what differs from the defaults";

/// A group of a view's items as a frontend lists it.
struct Titled<'a> {
    title: String,
    heading: Option<String>,
    items: Vec<&'a Item>,
}

/// How many notifications told are kept.
const TOLD: usize = 50;

fn state_of(view: mission_views::ViewId, item: &Item) -> is::ItemState {
    if view == crate::mission::ci_view::ID {
        return match mission_views::ci_state(item) {
            "running" => is::ItemState::Working,
            "passing" => is::ItemState::Passed,
            _ => is::ItemState::Failed,
        };
    }
    let is_landing = view == crate::mission::landing_view::ID;
    match item.state {
        State::Attention => is::ItemState::NeedsYou,
        // Its row of failed full tests, gone on past or not.
        _ if item.data.get("broken").is_some() => is::ItemState::Failed,
        State::Active if is_landing => is::ItemState::Landing,
        State::Idle if is_landing => is::ItemState::Passed,
        State::Active => is::ItemState::Working,
        State::Idle => is::ItemState::Idle,
    }
}

/// What one of your PRs waits on.
#[derive(Clone, Copy, PartialEq, Eq)]
enum PrStands {
    NeedsYou,
    Waiting,
    Landing,
    Merged,
}

impl PrStands {
    fn state(self) -> is::ItemState {
        match self {
            Self::NeedsYou => is::ItemState::NeedsYou,
            Self::Waiting => is::ItemState::Working,
            Self::Landing => is::ItemState::Landing,
            Self::Merged => is::ItemState::Passed,
        }
    }

    /// One in the merge queue is landing whatever its review and checks say,
    /// and one approved only once nothing of it is yours to do.
    fn of(item: &Item) -> PrStands {
        let is_in = |column: &str| item.group.as_deref() == Some(column);
        let (review, checks) = (&item.data["review"], &item.data["checks"]);
        if is_in("Merged") {
            Self::Merged
        } else if is_in(prboard::LANDING) {
            Self::Landing
        } else if is_in("Draft") || review == "CHANGES_REQUESTED" || checks == "failure" {
            Self::NeedsYou
        } else if review == "APPROVED" {
            Self::Landing
        } else {
            Self::Waiting
        }
    }
}

/// The PR board's line: how many are open, and how many of them need you.
fn pr_line(view: &View) -> String {
    let stands = view.data.items.iter().map(PrStands::of);
    let (mut open, mut yours) = (0, 0);
    for stands in stands {
        open += usize::from(stands != PrStands::Merged);
        yours += usize::from(stands == PrStands::NeedsYou);
    }
    match yours {
        0 => format!("{open} open"),
        1 => format!("{open} open · 1 needs you"),
        n => format!("{open} open · {n} need you"),
    }
}

/// Where a PR stands on the board, as its card says it.
fn board_pr_of(item: &Item) -> Option<is::BoardPr> {
    let column = match item.group.as_deref()? {
        "Draft" => is::PrColumn::Draft,
        "In review" => is::PrColumn::InReview,
        "Changes asked" => is::PrColumn::ChangesAsked,
        "Approved" => is::PrColumn::Approved,
        prboard::LANDING => is::PrColumn::Landing,
        "Merged" => is::PrColumn::Merged,
        _ => return None,
    };
    let data = &item.data;
    let text = |k: &str| data[k].as_str().filter(|t| !t.is_empty());
    let names = |k: &str| -> Vec<String> {
        let names = data[k].as_array().into_iter().flatten();
        names
            .filter_map(|n| n.as_str().map(str::to_string))
            .collect()
    };
    Some(is::BoardPr {
        column,
        asked: names("asked"),
        approved_by: names("approvedBy"),
        landing: text("place").map(str::to_string),
        // The board lists only your own.
        merged_by: text("mergedBy").map(|name| is::MergedBy {
            name: name.to_string(),
            you: text("author") == Some(name),
        }),
    })
}

pub(super) fn pr_about(item: &Item) -> Option<wire::PrId> {
    // A row of the Landing view names its PR by the way it lands.
    let named = ["pr", "prqueue", "queue", "landed"].map(|k| &item.data[k]);
    let pr = named.into_iter().find(|pr| pr["repo"].is_string())?;
    let (repo, number) = (pr["repo"].as_str()?, pr["number"].as_u64()?);
    TabPr::parse(&format!("{repo}#{number}")).map(|pr| wire::PrId(pr.key()))
}

/// The tab an item leads to.
fn tab_about(item: &Item) -> Option<wire::TabId> {
    match item.target {
        Target::Tab(tab) => Some(tab_id(tab)),
        _ => None,
    }
}

fn ticket_about(item: &Item) -> Option<wire::TicketId> {
    let ticket = Ticket::parse(item.data["ticket"].as_str()?)?;
    Some(wire::TicketId(ticket.arg()))
}

/// The first line of one of autopilot's items, none for its headings. Only
/// for its own view: another's items use these names for data of their own.
fn worked_text(item: &Item) -> Option<&str> {
    let data = &item.data;
    let text = data["pilot"]["item"].as_str();
    text.or(data["next"].as_str()).or(data["skipped"].as_str())
}

/// The issue one of autopilot's items is, or the ticket a note's item names.
fn worked_ticket(item: &Item) -> Option<Ticket> {
    let text = worked_text(item)?;
    let issue = issues::reference_in(text);
    let issue = issue.map(|(repo, number)| Ticket::Issue { repo, number });
    let ticket = issue.or_else(|| tickets::in_name(text));
    ticket.filter(|t| t.source().is_on())
}

/// How autopilot's work on an item goes, from its card's data
/// (`pilot_view::items`). A note's name is told to the computer alone.
fn work_about(audience: Audience, item: &Item) -> Option<is::Work> {
    let text = worked_text(item)?;
    let (data, pilot) = (&item.data, &item.data["pilot"]);
    let is_full = audience == Audience::Full;
    let note = |file: &Value| {
        let file = file.as_str().filter(|f| is_full && !f.is_empty())?;
        Some(wire::NoteId(file.to_string()))
    };
    let tab = |tab: &Value| Some(tab_id(tab.as_str()?.parse::<TabId>().ok()?));
    let small = |n: &Value| u32::try_from(n.as_u64()?).ok();
    let seconds = |n: &Value| n.as_i64().map(|s| s * 1000);
    let is_issue = issues::reference_in(text).is_some();
    let title = text.split_once(": ").filter(|_| is_issue);
    let start_failed = data["startFailed"].as_str();
    let place = small(&data["place"]);
    let says = if data["skipped"].is_string() {
        "skipped by you".into()
    } else if pilot.is_object() && pilot["closed"] != true {
        // Its tab's number leads it, which the tab itself says.
        let detail = item.detail.split_once(" · ");
        detail.map_or(item.detail.as_str(), |(_, w)| w).to_string()
    } else if start_failed.is_none() && place == Some(1) {
        "opens next".into()
    } else {
        item.detail.clone()
    };
    let after = data["after"].as_array().into_iter().flatten();
    let plan = note(&data["planFile"]);
    let edition = data["plan"]
        .as_str()
        .filter(|_| plan.is_some())
        .map(|text| {
            let mut hasher = DefaultHasher::new();
            text.hash(&mut hasher);
            format!("{:x}", hasher.finish())
        });
    let page = worked_ticket(item)
        .filter(|_| is_full && (is_issue || plan.is_none()))
        .filter(|_| settings::is_on(settings::Key::BROWSER_VIEW))
        .and_then(|t| t.link_now());
    Some(is::Work {
        title: title.map_or(text, |(_, words)| words).to_string(),
        // A closed landing's tab id may be another tab's since.
        tab: tab(&pilot["tab"]).filter(|_| pilot["closed"] != true),
        place,
        priority: small(&data["priority"]).and_then(|p| u8::try_from(p).ok()),
        says,
        progress: small(&pilot["done"]).map(|done| Progress {
            done,
            of: pilot_view::STAGES.len() as u32,
        }),
        failed: pilot["failed"] == true || start_failed.is_some(),
        started: seconds(&pilot["started"]),
        ended: seconds(&pilot["ended"]),
        lands_by: pilot["way"]
            .as_str()
            .and_then(Way::parse)
            .map(|way| way.chip().to_string()),
        after: after
            .map(|on| is::Blocker {
                title: on["item"].as_str().unwrap_or_default().to_string(),
                tab: tab(&on["tab"]),
                plan: note(&on["plan"]),
            })
            .collect(),
        page,
        no_plan: (is_full && plan.is_none()).then(|| pilot_view::no_plan(data)),
        plan,
        plan_edition: edition,
    })
}

/// Where a ticket of the board's stands, its PR left for `prs_on`.
fn stands_of(item: &Item) -> Option<is::TicketStands> {
    let column = match item.group.as_deref()? {
        "Todo" => is::TicketColumn::Todo,
        "In progress" => is::TicketColumn::InProgress,
        "In review" => is::TicketColumn::InReview,
        "Done" => is::TicketColumn::Done,
        "Closed" => is::TicketColumn::Closed,
        _ => return None,
    };
    let data = &item.data;
    let tab = data["tab_id"].as_u64().and_then(|t| u32::try_from(t).ok());
    Some(is::TicketStands {
        column,
        status: data["state"].as_str().unwrap_or_default().into(),
        priority: match data["priority"].as_u64() {
            Some(1) => Some(is::TicketPriority::Urgent),
            Some(2) => Some(is::TicketPriority::High),
            Some(3) => Some(is::TicketPriority::Medium),
            Some(4) => Some(is::TicketPriority::Low),
            _ => None,
        },
        assignee: data["assignee"].as_str().map(str::to_string),
        tab: tab.map(|t| tab_id(TabId(t))),
        pr: None,
        updated_at: data["updated_at"].as_i64(),
    })
}

/// Gives each ticket no tab is on the PR whose branch names it, one still
/// open before one merged.
fn prs_on(view: &mut is::View, prs: &[Item]) {
    let is_open = |pr: &&&Item| pr.group.as_deref() != Some("Merged");
    for item in view.groups.iter_mut().flat_map(|g| &mut g.items) {
        let (Some(stands), Some(ticket)) = (&mut item.stands, &item.ticket) else {
            continue;
        };
        if stands.tab.is_some() {
            continue;
        }
        let its: Vec<&Item> = prs
            .iter()
            .filter(|pr| {
                let branch = pr.data["pr"]["branch"].as_str();
                branch.is_some_and(|b| linear::names(b, &ticket.0))
            })
            .collect();
        let pr = its.iter().find(is_open).or(its.first());
        stands.pr = pr.and_then(|pr| pr_about(pr));
    }
}

/// The Tickets view's line: the service they are in, and how many are open.
fn tickets_line(view: &View) -> String {
    let is_past = |i: &&Item| matches!(i.group.as_deref(), Some("Done" | "Closed"));
    let past = view.data.items.iter().filter(is_past).count();
    format!("Linear · {} open", view.data.items.len() - past)
}

fn standing_of(view: &View) -> is::Standing {
    let words = |text: &Option<String>| text.clone().filter(|t| !t.is_empty());
    if let Some(words) = words(&view.data.setup) {
        return is::Standing::NeedsSetup { words };
    }
    let empty = (view.loaded && view.data.items.is_empty())
        .then(|| words(&view.data.empty).unwrap_or_else(|| "Nothing here.".into()));
    if let Some(words) = words(&view.data.error) {
        return is::Standing::Failed { words, empty };
    }
    if !view.loaded {
        return is::Standing::Loading;
    }
    empty.map_or(is::Standing::Loaded, |words| is::Standing::Empty { words })
}

/// When the CI, the PRs or the Slack view was last read, or the Tickets view
/// last answered. No other view shows it, and each look would send one that
/// says it again; a look of the others' that failed says when it failed, not
/// how old what the view kept is.
fn read_at(view: &View, standing: &is::Standing, audience: Audience) -> Option<i64> {
    if view.id == TICKETS {
        return view.data.answered_at.filter(|_| audience == Audience::Full);
    }
    let shows_it = [crate::sources::CI, crate::sources::PRS].contains(&view.key().as_str())
        || view.id == crate::day::slack_view::ID;
    let is_said = shows_it && *standing == is::Standing::Loaded && audience == Audience::Full;
    view.data.at.filter(|_| is_said)
}

/// Autopilot's run, from its board's JSON (`Autopilot::board`): none while
/// it is off.
pub(crate) fn run_of(board: &Value) -> Option<is::AutopilotRun> {
    if board["on"] != Value::Bool(true) {
        return None;
    }
    let text = |k: &str| board[k].as_str().unwrap_or_default().to_string();
    let number = |k: &str| {
        let n = board[k].as_u64().unwrap_or_default();
        u32::try_from(n).unwrap_or(u32::MAX)
    };
    let is_on = |k: &str| board[k].as_bool().unwrap_or_default();
    let weekly = &board["weekly"];
    let tabs = board["tabs"].as_array().map_or(&[][..], Vec::as_slice);
    Some(is::AutopilotRun {
        note: text("note"),
        paused: is_on("paused"),
        paused_at: board["pausedAt"].as_i64().map(|s| s * 1000),
        away: is_on("away"),
        held: board["held"].as_str().map(str::to_string),
        said: text("said"),
        tabs_at_once: number("slots"),
        spent: board["spent"].as_f64().unwrap_or_default(),
        spend_limit: board["limit"].as_f64().filter(|l| *l > 0.0),
        weekly: weekly["resetsAt"].as_i64().map(|at| is::WeeklyLimit {
            limit: weekly["limit"].as_f64().unwrap_or_default(),
            used: weekly["used"].as_f64().unwrap_or_default(),
            resets_at: at * 1000,
        }),
        done_by: text("eta"),
        landed_today: number("landedToday"),
        tabs: tabs
            .iter()
            .filter_map(|t| {
                Some(is::AutopilotTab {
                    tab: tab_id(t["tab"].as_str()?.parse::<TabId>().ok()?),
                    group: t["column"].as_str().unwrap_or_default().to_string(),
                    started: t["started"].as_i64().map(|s| s * 1000),
                })
            })
            .collect(),
    })
}

/// A setting's value as text, which a choice of it is sent back as.
pub(super) fn value_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// The value a setting takes for what was sent, none when it takes none.
pub(super) fn value_given(setting: &Setting, given: &str) -> Option<Value> {
    let chosen = setting.choices.iter().flatten();
    let chosen = chosen.map(|c| &c.value).find(|v| value_text(v) == given);
    // A number too is kept as its digits.
    let typed = setting.typed.as_ref().map(|_| Value::from(given.trim()));
    let on_off = given.parse::<bool>().ok().map(Value::Bool);
    let value = chosen
        .cloned()
        .or(typed)
        .or(on_off.filter(|_| setting.choices.is_none()))?;
    setting.valid(&value).then_some(value)
}

pub(super) fn choices_of(setting: &Setting) -> Vec<Choice> {
    let choices = setting.choices.iter().flatten();
    choices
        .map(|c| Choice {
            value: value_text(&c.value),
            words: c.label.clone(),
            detail: String::new(),
            group: None,
        })
        .collect()
}

fn setting_of(setting: &Setting) -> wire::settings::Setting {
    wire::settings::Setting {
        name: setting.key.clone(),
        category: setting.category.clone(),
        words: setting.label.clone(),
        detail: setting.description.clone(),
        kind: match (&setting.choices, &setting.typed) {
            (_, Some(_)) => wire::settings::SettingKind::Words,
            (Some(_), None) => wire::settings::SettingKind::OneOf,
            (None, None) => wire::settings::SettingKind::OnOff,
        },
        choices: choices_of(setting),
        value: match &setting.value {
            Value::Bool(on) => wire::settings::SettingValue::On(*on),
            other => wire::settings::SettingValue::Is(value_text(other)),
        },
        scope: if setting.scope.is_synced() {
            wire::settings::SettingScope::Everywhere
        } else {
            wire::settings::SettingScope::ThisComputer
        },
    }
}

/// What became of a notification, none for any other item.
fn notice_about(item: &Item) -> Option<is::Notice> {
    let (sidebar, led_to) = history::notice_of(item)?;
    let sidebar = match Sidebar::of_word(sidebar)? {
        Sidebar::Shown => is::InSidebar::Shown,
        Sidebar::Dismissed => is::InSidebar::Dismissed,
        Sidebar::Read => is::InSidebar::Read,
        Sidebar::Older => is::InSidebar::Older,
    };
    let led_to = Some(led_to).filter(|w| !w.is_empty());
    Some(is::Notice {
        sidebar,
        led_to: led_to.map(str::to_string),
    })
}

/// The routine an item of the Routines view is.
#[cfg(feature = "routines")]
fn routine_of(view: mission_views::ViewId, item: &Item) -> Option<is::Routine> {
    let is_its = view == crate::routines::mission_view::ID;
    is_its.then(|| crate::routines::view::told(item)).flatten()
}

#[cfg(not(feature = "routines"))]
fn routine_of(_view: mission_views::ViewId, _item: &Item) -> Option<is::Routine> {
    None
}

/// The option an item of the Settings view is.
fn option_of(view: mission_views::ViewId, item: &Item) -> Option<is::SettingOption> {
    let control = settings_view::control_of(item).filter(|_| view == settings_view::ID)?;
    let data = &item.data;
    Some(is::SettingOption {
        control,
        value: data["value"].as_str().unwrap_or_default().to_string(),
        changed: data["changed"] == true,
        file: settings_view::file_of(Some(item)),
    })
}

/// The Settings view's groups, each with what it is listed under: a
/// category by its own name, and your files each by itself, whichever of the
/// terminal's categories they share.
fn settings_groups(view: &View) -> Vec<Titled<'_>> {
    let all = settings::shown_settings();
    let names = settings::categories(&all);
    let mut out: Vec<Titled> = Vec::new();
    for group in views::groups(view) {
        let is_own = |item: &&Item| item.data.get("own").is_some();
        if !group.items.iter().any(is_own) {
            let named = settings::category_group(&group.title);
            out.push(Titled {
                title: named.map_or(group.title.as_str(), |(_, name)| name).into(),
                heading: settings::group_of(&group.title, &names).map(str::to_string),
                items: group.items,
            });
            continue;
        }
        for item in group.items {
            let file = settings_view::file_of(Some(item)).unwrap_or_default();
            match out.last_mut().filter(|g| g.title == file) {
                Some(g) => g.items.push(item),
                None => out.push(Titled {
                    title: file,
                    heading: Some(YOUR_FILES.into()),
                    items: vec![item],
                }),
            }
        }
    }
    out
}

/// The Routines view's line, as mission control's header says it.
#[cfg(feature = "routines")]
fn routines_line(view: &View) -> Option<String> {
    let is_its = view.id == crate::routines::mission_view::ID && !view.data.items.is_empty();
    is_its.then(|| crate::routines::view::bar_words(view, &crate::util::local_now()))
}

#[cfg(not(feature = "routines"))]
fn routines_line(_view: &View) -> Option<String> {
    None
}

/// A group's items, each with the sub-heading it is under: a source of many
/// notifications split as mission control splits it, but on the phone, whose
/// list has no sub-headings.
fn parts_of(is_split: bool, items: Vec<&Item>) -> Vec<(Option<String>, &Item)> {
    let parts = if is_split {
        history::split(items)
    } else {
        vec![(None, items)]
    };
    let parts = parts.into_iter();
    parts
        .flat_map(|(part, held)| {
            let label = part.map(|(_, label)| label);
            held.into_iter().map(move |item| (label.clone(), item))
        })
        .collect()
}

/// A view with what can be done to it and to each of its items, given each
/// by its place among them. A PR's state is what it waits on, but on the
/// phone.
pub(crate) fn view_of(
    audience: Audience,
    view: &View,
    holds: Option<is::ViewHolds>,
    offers: Vec<Offer>,
    item_offers: &dyn Fn(usize, &Item) -> Vec<Offer>,
) -> is::View {
    let is_usage = view.id == crate::usage::usage_view::ID;
    let is_resources = view.id == crate::usage::resources_view::ID;
    let is_autopilot = view.id == crate::autopilot::mission_view::ID;
    let mut line = match &holds {
        Some(is::ViewHolds::Usage(usage)) => line_of(usage),
        Some(is::ViewHolds::Landing { repositories }) if audience == Audience::Full => {
            told::line(repositories).unwrap_or_else(|| views::line(view))
        }
        Some(is::ViewHolds::Resources { .. }) if view.loaded => resources::LINE.into(),
        _ if is_usage && !view.loaded => "Loading…".into(),
        _ if view.id == TICKETS && !view.data.items.is_empty() => tickets_line(view),
        _ => routines_line(view).unwrap_or_else(|| views::line(view)),
    };
    let is_pr_board = view.id == PRS && audience == Audience::Full;
    if is_pr_board && !view.data.items.is_empty() {
        line = pr_line(view);
    }
    let needing = if is_pr_board {
        let is_yours = |i: &&Item| PrStands::of(i) == PrStands::NeedsYou;
        view.data.items.iter().filter(is_yours).collect()
    } else {
        Server::needing_you(view)
    };
    let groups: Vec<Titled> = if is_usage {
        Vec::new()
    } else if view.id == settings_view::ID && audience == Audience::Full {
        line = SETTINGS_LINE.into();
        settings_groups(view)
    } else if is_autopilot && audience == Audience::Full {
        // Its board's columns, and what its heading says over them.
        let heading = view
            .data
            .items
            .iter()
            .find(|i| mission_views::is_summary(i));
        if let Some(heading) = heading {
            line = [heading.title.as_str(), heading.detail.as_str()]
                .into_iter()
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" · ");
        }
        let place = |title: &str| pilot_view::COLUMNS.iter().position(|c| *c == title);
        let mut groups = views::groups(view);
        groups.sort_by_key(|g| place(&g.title).unwrap_or(pilot_view::COLUMNS.len()));
        groups
            .into_iter()
            .map(|g| Titled {
                title: g.title,
                heading: None,
                items: g.items,
            })
            .collect()
    } else if view.id == crate::usage::reopen_view::ID && audience == Audience::Full {
        let groups = reopens::groups(view);
        if !groups.is_empty() {
            line = reopens::line(&groups);
        }
        let titled = groups.into_iter();
        titled
            .map(|(title, items)| Titled {
                title: title.into(),
                heading: None,
                items,
            })
            .collect()
    } else {
        let groups = views::groups(view).into_iter();
        groups
            .map(|g| Titled {
                title: g.title,
                heading: None,
                items: g.items,
            })
            .collect()
    };
    let state_in = |item: &Item| match is_pr_board {
        true => PrStands::of(item).state(),
        false => state_of(view.id, item),
    };
    let limits_near = match &holds {
        Some(is::ViewHolds::Usage(usage)) => {
            let near = |l: &&is::Limit| l.state != is::LimitState::Fine;
            Some(usage.limits.iter().filter(near).count())
        }
        _ => None,
    };
    let needs_you = limits_near.unwrap_or(needing.len());
    // The unread ones are of every state, and those read keep theirs.
    let is_notifications = view.id == crate::mission::notifications_view::ID;
    let attention = needing.iter().find(|i| i.state == State::Attention);
    let first = attention
        .filter(|_| is_notifications)
        .or(needing.first())
        .copied();
    let listed_first = groups.first().and_then(|g| g.items.first().copied());
    let first = first.or(listed_first.filter(|_| !is_notifications));
    let mut places = 0..;
    let standing = standing_of(view);
    is::View {
        id: wire::ViewId(view.key()),
        heading: mission_views::place_of(view.id).0.name().to_string(),
        title: mission_views::bar_title(view).to_string(),
        line,
        needs_you: u32::try_from(needs_you).unwrap_or(u32::MAX),
        state: match first {
            _ if is_usage && needs_you > 0 => is::ItemState::NeedsYou,
            Some(item) if !is_usage => state_in(item),
            _ => is::ItemState::Idle,
        },
        groups: groups
            .into_iter()
            .map(|group| is::ItemGroup {
                title: group.title,
                heading: group.heading,
                item: None,
                is_folded: false,
                items: parts_of(is_notifications && audience == Audience::Full, group.items)
                    .into_iter()
                    .map(|(part, item)| is::Item {
                        id: wire::ItemId(history::own_id(item)),
                        // Without the sidebar's own key for joining a meeting.
                        title: crate::mission::notifications_view::menu_title(item),
                        detail: item.detail.clone(),
                        time: item.time,
                        state: state_in(item),
                        tab: tab_about(item),
                        pr: pr_about(item),
                        ticket: ticket_about(item).or_else(|| {
                            let is_told = is_autopilot && audience == Audience::Full;
                            let ticket = is_told.then(|| worked_ticket(item)).flatten()?;
                            Some(wire::TicketId(ticket.arg()))
                        }),
                        search_text: item.data["search"].as_str().unwrap_or_default().into(),
                        part,
                        notice: notice_about(item),
                        run: super::ci::run_of(item),
                        routine: routine_of(view.id, item),
                        news: None,
                        option: option_of(view.id, item),
                        resources: is_resources.then(|| resources::tab(item)).flatten(),
                        slot: is_resources.then(|| resources::slot(item)).flatten(),
                        work: is_autopilot.then(|| work_about(audience, item)).flatten(),
                        key: None,
                        board: board_pr_of(item).filter(|_| view.id == PRS),
                        reopens: reopens::about(item),
                        mapped: None,
                        slack: None,
                        stands: stands_of(item).filter(|_| view.id == TICKETS),
                        offers: places
                            .next()
                            .map_or_else(Vec::new, |at| item_offers(at, item)),
                    })
                    .collect(),
            })
            .collect(),
        offers,
        read_at: read_at(view, &standing, audience),
        note: (view
            .data
            .head
            .get("note")
            .and_then(serde_json::Value::as_str))
        .filter(|_| audience == Audience::Full)
        .map(str::to_string),
        standing,
        holds,
    }
}

impl Server {
    /// Whether an item of autopilot's is on a ticket, or has a plan note,
    /// of this id.
    pub(super) fn is_autopilots(&self, id: &str) -> bool {
        self.autopilots_items().iter().any(|item| {
            item.data["planFile"] == id || worked_ticket(item).is_some_and(|t| t.arg() == id)
        })
    }

    pub(super) fn autopilots_tickets(&self) -> Vec<Ticket> {
        let items = self.autopilots_items();
        items.iter().filter_map(worked_ticket).collect()
    }

    fn autopilots_items(&self) -> Vec<Item> {
        let pilot = self.part::<crate::autopilot::Autopilot>();
        pilot.view(self, true, &[]).unwrap_or_default()
    }

    pub(super) fn views_part(&mut self, audience: Audience, _now: &mut Now) -> Vec<is::View> {
        // The phone's own look keeps Usage too, the one of them it lists.
        let kinds: &[ViewKind] = match audience {
            Audience::Full => &[ViewKind::Usage, ViewKind::Reopen, ViewKind::Resources],
            Audience::Phone => &[ViewKind::Usage],
        };
        self.with(|p: &mut crate::usage::Usage, ctx| {
            for kind in kinds {
                p.keep_within(ctx, *kind, MINUTE);
            }
            if audience == Audience::Full {
                p.keep_sessions_within(ctx, MINUTE);
            }
        });
        if audience == Audience::Full {
            self.own_views_kept();
            self.worktrees_known();
        }
        let shown = self.views_for(audience);
        let goes_to = self.goes_to(audience);
        let facts = self.menu_facts();
        let mut views: Vec<is::View> = shown
            .iter()
            .map(|view| self.view_as_seen(audience, view, &shown, &facts, &goes_to))
            .collect();
        // One a new build has yet to read stays as the last build had it.
        if let Some(Holds::Views { views: was }) = self
            .part::<Frontends>()
            .last_sent(audience, &Followed::Views)
        {
            for view in &mut views {
                if view.standing == is::Standing::Loading
                    && let Some(last) = was.iter().find(|w| w.id == view.id)
                {
                    *view = last.clone();
                }
            }
        }
        views
    }

    fn view_as_seen(
        &mut self,
        audience: Audience,
        view: &View,
        shown: &[View],
        facts: &MenuFacts,
        goes_to: &dyn Fn(TabId) -> Option<String>,
    ) -> is::View {
        let holds = if view.id == crate::usage::usage_view::ID {
            usage_of(audience, view).map(is::ViewHolds::Usage)
        } else if view.id == crate::autopilot::mission_view::ID {
            let board = self.with(|a: &mut crate::autopilot::Autopilot, ctx| a.board(ctx));
            Some(is::ViewHolds::Autopilot {
                run: run_of(&board),
            })
        } else if view.id == landing_view::ID {
            let now = crate::util::now_ms();
            Some(is::ViewHolds::Landing {
                repositories: told::repositories(&view.data.items, now),
            })
        } else if view.id == crate::usage::resources_view::ID {
            Some(resources::holds(&view.data.head))
        } else if view.id == crate::day::calendar_view::ID {
            self.calendar_held(view, shown).map(is::ViewHolds::Calendar)
        } else {
            None
        };
        let acted_on = self.view_acted_on(audience, view, None);
        // Two weeks of notifications are a long list to build menus for at
        // each change: the first listed have theirs, and the app asks an older one's
        // as it opens.
        let is_long =
            audience == Audience::Full && view.id == crate::mission::notifications_view::ID;
        let most = if is_long {
            views::SCREENFUL
        } else {
            usize::MAX
        };
        let mut seen = view_of(
            audience,
            view,
            holds,
            self.view_offers(view),
            &|at, item| {
                if at < most {
                    self.item_offers(facts, audience, &acted_on, item, goes_to)
                } else {
                    Vec::new()
                }
            },
        );
        if view.id == crate::mission::inbox_view::ID {
            let links = self.part::<crate::sources::Sources>().inbox_links();
            let tz = jiff::tz::TimeZone::system();
            super::inbox::tell(&mut seen, view, links, crate::util::now_ms(), &tz);
        }
        if view.id == crate::mission::keys_view::ID && audience == Audience::Full {
            let counts = self.part::<crate::usage::Usage>().keys_read();
            let counts = settings::is_on(settings::Key::HABITS).then_some(counts);
            super::keys::tell(&mut seen, view, counts);
        }
        if view.id == crate::mission::work_map_view::ID {
            self.tell_work_map(&mut seen, view);
        }
        if audience == Audience::Full && view.id == crate::day::slack_view::ID {
            self.slack_rows(view, &mut seen);
        }
        if view.id == TICKETS
            && let Some(board) = self.part::<sources::Sources>().view(sources::PRS)
        {
            prs_on(&mut seen, &board.items);
        }
        if is_long {
            self.notices_as_listed(&mut seen);
        }
        seen
    }

    // ── Notifications ───────────────────────────────────────────────────────

    /// Tells the frontends of a notice, kept for one that connects later.
    /// Whether one of them on the computer shows it, used since `app`, the
    /// macOS app attached beside them, was. One `is_seen`, about what is in
    /// front already, comes read, so nobody shows a banner for it.
    pub(crate) fn frontend_told(
        &self,
        notice: &Notice,
        app: Option<std::time::Instant>,
        is_seen: bool,
    ) -> bool {
        let ask = notice.ask.as_ref().map(|ask| is::NotificationAsk {
            pane: pane_id(ask.pane),
            prompt: ask.prompt.as_ref().map(|hash| prompt_id(ask.pane, hash)),
            answers: ask
                .answers
                .iter()
                .map(|a| Choice {
                    value: a.reply.clone(),
                    words: a.label.clone(),
                    detail: String::new(),
                    group: None,
                })
                .collect(),
        });
        let told = is::Notification {
            id: wire::NotificationId(String::new()),
            title: notice.title.clone(),
            text: notice.text.clone(),
            at: crate::util::now_ms(),
            tab: notice.tab.map(tab_id),
            asks: ask,
            read: is_seen,
        };
        let _ = self
            .tx
            .send(Event::to::<Frontends>(FrontendsEvent::Told(Box::new(told))));
        let connections = self.part::<Frontends>().connections.values();
        connections
            .filter(|c| c.notifies && c.on_the_computer())
            .any(|c| app.is_none_or(|used| c.used >= Some(used)))
    }

    pub(super) fn frontend_keeps_told(&mut self, mut told: is::Notification) {
        let f = self.part_mut::<Frontends>();
        told.id = wire::NotificationId(format!("told:{}", f.number()));
        f.told.push_back(told);
        while f.told.len() > TOLD {
            f.told.pop_front();
        }
        self.frontends_changed();
    }

    /// A tab has been seen: the notifications told about it are read.
    pub(crate) fn frontend_tab_seen(&mut self, tab: TabId) {
        let is_its = |told: &&mut is::Notification| told.tab == Some(tab_id(tab));
        let told = self.part_mut::<Frontends>().told.iter_mut();
        told.filter(is_its).for_each(|told| told.read = true);
    }

    /// The tabs' and the apps' notifications told, then the ones the
    /// sidebar lists.
    pub(super) fn notifications_part(&self, audience: Audience) -> Vec<is::Notification> {
        let told = self.part::<Frontends>().told.iter().map(|told| {
            let mut told = told.clone();
            let asked = told.asks.is_some();
            // One about a prompt since answered asks nothing, and is done
            // with.
            told.asks = told.asks.take().filter(|asks| match &asks.prompt {
                Some(prompt) => prompt_named(prompt).is_some_and(|(pane, hash)| {
                    let found = self.remote_prompt_of(pane);
                    found.is_some_and(|p| crate::agent::screen::hash_of(&p) == hash)
                }),
                None => self.remote_asking(PaneId(asks.pane.0)),
            });
            told.read |= asked && told.asks.is_none();
            told
        });
        let listed = self.sidebar_notice_items();
        let listed = listed.into_iter().map(|item| is::Notification {
            id: wire::NotificationId(item.id),
            title: item.title,
            text: item.detail,
            at: item.time.unwrap_or_default(),
            tab: match item.target {
                Target::Tab(tab) => Some(tab_id(tab)),
                _ => None,
            },
            asks: None,
            read: item.state != State::Attention,
        });
        let mut all: Vec<is::Notification> = told.chain(listed).collect();
        let waiting = self.notifications_waited_for(audience);
        let waiting = waiting.filter(|w| !all.iter().any(|n| n.id == w.id));
        let waiting: Vec<_> = waiting.cloned().collect();
        all.extend(waiting);
        all
    }

    /// The listed notifications the last build sent whose source hasn't
    /// answered yet in this one, for `SOURCES_ANSWER` at most, so none goes
    /// and comes back as new.
    fn notifications_waited_for(
        &self,
        audience: Audience,
    ) -> impl Iterator<Item = &is::Notification> {
        let f = self.part::<Frontends>();
        let is_new = f.settling.is_some_and(|at| at.elapsed() < SOURCES_ANSWER);
        let sent = f.last_sent(audience, &Followed::Notifications);
        let sent = match sent.filter(|_| is_new) {
            Some(Holds::Notifications { notifications }) => notifications.as_slice(),
            _ => &[],
        };
        let answered = &self.part::<Notices>().history.answered;
        sent.iter().filter(move |n| {
            let source = n.id.0.split_once('\t').map(|(source, _)| source);
            source.is_some_and(|s| !answered.contains(s))
        })
    }

    pub(super) fn settings_part(&self) -> Vec<wire::settings::Setting> {
        settings::shown_settings().iter().map(setting_of).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::board_view::TICKETS;
    use crate::mission::views::ViewId;

    fn setting(key: &str) -> Setting {
        let mut schema = settings::schema().into_iter();
        schema.find(|s| s.key == key).unwrap()
    }

    #[test]
    fn a_setting_takes_only_a_value_of_its_own() {
        let on_off = setting("github");
        assert_eq!(value_given(&on_off, "false"), Some(Value::Bool(false)));
        assert_eq!(value_given(&on_off, "sometimes"), None);
        let one_of = setting("done_clears");
        assert_eq!(value_given(&one_of, "prompt"), Some(Value::from("prompt")));
        assert_eq!(value_given(&one_of, "true"), None);
        assert_eq!(setting_of(&one_of).kind, wire::settings::SettingKind::OneOf);
        let number = setting("lone_pane_width");
        assert_eq!(value_given(&number, "150"), Some(Value::from("150")));
        assert_eq!(value_given(&number, "wide"), None);
        let empty = setting("new_tab_home");
        assert_eq!(value_given(&empty, ""), Some(Value::from("")));
    }

    #[test]
    fn failed_full_tests_never_read_as_passed() {
        let landing = crate::mission::landing_view::ID;
        let row = Item::new("full", "main's full tests failed").state(State::Idle);
        let gone_on_past = row
            .clone()
            .data(serde_json::json!({ "broken": { "held": false } }));
        assert_eq!(state_of(landing, &row), is::ItemState::Passed);
        assert_eq!(state_of(landing, &gone_on_past), is::ItemState::Failed);
    }

    /// A PR of the board's, in a column with a review and its checks.
    fn board_pr(number: u64, column: &str, review: &str, checks: &str) -> Item {
        Item::new(format!("pr-{number}"), format!("#{number} A change"))
            .group(column)
            .data(serde_json::json!({
                "pr": { "number": number, "repo": "acme/web" },
                "review": review, "checks": checks,
            }))
    }

    #[test]
    fn each_pr_is_in_its_column_with_what_it_waits_on() {
        let mut items = vec![
            board_pr(1, "Draft", "", "success"),
            board_pr(2, "In review", "REVIEW_REQUIRED", "failure"),
            board_pr(3, "Approved", "APPROVED", "success"),
            board_pr(4, "Approved", "APPROVED", "failure"),
            board_pr(5, "Landing", "", "failure"),
            board_pr(6, "Merged", "APPROVED", "success"),
            board_pr(7, "In review", "REVIEW_REQUIRED", "pending"),
            board_pr(8, "Changes asked", "CHANGES_REQUESTED", "success"),
        ];
        items[1].data["asked"] = serde_json::json!(["ben"]);
        items[2].data["approvedBy"] = serde_json::json!(["ana", "sam"]);
        items[4].data["place"] = "train 1a2b".into();
        items[5].data["author"] = "alex".into();
        items[5].data["mergedBy"] = "alex".into();
        let view = View {
            id: PRS,
            title: "PRs".into(),
            data: crate::items::ViewData {
                items,
                ..Default::default()
            },
            loaded: true,
        };
        let sent = |audience| view_of(audience, &view, None, Vec::new(), &|_, _| Vec::new());
        let full = sent(Audience::Full);
        let titles: Vec<_> = full.groups.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, prboard::COLUMNS);
        assert_eq!(
            (full.line.as_str(), full.needs_you),
            ("7 open · 4 need you", 4)
        );
        assert_eq!(full.state, is::ItemState::NeedsYou);
        let items: Vec<_> = full.groups.into_iter().flat_map(|g| g.items).collect();
        let find = |id: &str| items.iter().find(|i| i.id.0 == id).unwrap();
        let states = ["pr-1", "pr-2", "pr-3", "pr-6", "pr-7"].map(|id| find(id).state);
        let expected = [
            is::ItemState::NeedsYou,
            is::ItemState::NeedsYou,
            is::ItemState::Landing,
            is::ItemState::Passed,
            is::ItemState::Working,
        ];
        assert_eq!(states, expected);
        let board = |id: &str| find(id).board.clone().unwrap();
        assert_eq!(board("pr-2").column, is::PrColumn::InReview);
        assert_eq!(board("pr-2").asked, ["ben"]);
        assert_eq!(board("pr-3").approved_by, ["ana", "sam"]);
        assert_eq!(board("pr-5").landing.as_deref(), Some("train 1a2b"));
        assert!(board("pr-6").merged_by.unwrap().you);
        let phones = sent(Audience::Phone);
        assert_eq!(phones.groups[0].title, "Draft");
        let drafts = phones.groups[0].items[0].board.as_ref();
        assert_eq!(drafts.map(|b| b.column), Some(is::PrColumn::Draft));
    }

    #[test]
    fn only_a_ci_prs_or_slack_view_whose_last_look_answered_says_when_it_was_read() {
        let view = |id, error: Option<&str>| View {
            id,
            title: String::new(),
            data: crate::items::ViewData {
                items: vec![Item::new("a", "A run")],
                error: error.map(str::to_string),
                at: Some(1_790_000_000_000),
                ..Default::default()
            },
            loaded: true,
        };
        let read = |audience, view: &View| {
            view_of(audience, view, None, Vec::new(), &|_, _| Vec::new()).read_at
        };
        let ci = view(ViewId::new(crate::sources::CI), None);
        assert_eq!(read(Audience::Full, &ci), Some(1_790_000_000_000));
        assert_eq!(read(Audience::Phone, &ci), None);
        assert_eq!(
            read(Audience::Full, &view(PRS, None)),
            Some(1_790_000_000_000)
        );
        let slack = view(crate::day::slack_view::ID, None);
        assert_eq!(read(Audience::Full, &slack), Some(1_790_000_000_000));
        assert_eq!(read(Audience::Phone, &slack), None);
        assert_eq!(read(Audience::Full, &view(TICKETS, None)), None);
        let failed = view(
            ViewId::new(crate::sources::CI),
            Some("GitHub can't be reached"),
        );
        assert_eq!(read(Audience::Full, &failed), None, "when it failed");
    }

    #[test]
    fn autopilots_items_say_how_their_work_goes() {
        let next = Item::new("next:a", "1. acme/web#7: Retry a hook")
            .group("Next up")
            .data(serde_json::json!({
                "next": "acme/web#7: Retry a hook", "place": 1, "priority": 2,
                "planName": "acme/web#7", "plan": "ready",
            }));
        let held = Item::new("held:b", "Count the retries")
            .group("Blocked")
            .detail("waits on acme/web#7: Retry a hook")
            .data(serde_json::json!({
                "next": "Count the retries", "planFile": "Plans/Count.md",
                "after": [{ "item": "acme/web#7: Retry a hook", "tab": "@3", "plan": "Plans/Retry.md" }],
            }));
        let pilot = |tab: &str, closed: bool, detail: &str| {
            Item::new(format!("pilot:{tab}"), "Log the retries")
                .group(if closed { "Landed" } else { "Landing" })
                .detail(detail)
                .data(serde_json::json!({ "pilot": {
                    "tab": tab, "item": "Log the retries", "done": 7, "failed": !closed,
                    "closed": closed, "started": 100, "ended": 160, "way": "auto-merge",
                }}))
        };
        let heading = Item::new("header:autopilot", "web")
            .detail("1 of 2 working")
            .data(serde_json::json!({ "header": true, "summary": true }));
        let items = vec![
            heading,
            next,
            held,
            pilot("@3", false, "tab 3 · testing · 2 left"),
            pilot("@4", true, "landed abc, its tab closed"),
        ];
        let view = View {
            id: crate::autopilot::mission_view::ID,
            title: "Autopilot".into(),
            data: crate::items::ViewData {
                items,
                ..Default::default()
            },
            loaded: true,
        };
        let sent = |audience| view_of(audience, &view, None, Vec::new(), &|_, _| Vec::new());
        let full = sent(Audience::Full);
        assert_eq!(full.line, "web · 1 of 2 working");
        let titles: Vec<&str> = full.groups.iter().map(|g| g.title.as_str()).collect();
        assert_eq!(titles, ["Next up", "Blocked", "Landing", "Landed"]);
        let work =
            |view: &is::View, group: usize| view.groups[group].items[0].work.clone().unwrap();
        let next = work(&full, 0);
        assert_eq!(next.title, "Retry a hook");
        assert_eq!(next.says, "opens next");
        assert_eq!((next.place, next.priority), (Some(1), Some(2)));
        assert_eq!(
            full.groups[0].items[0].ticket,
            Some(wire::TicketId("acme/web#7".into()))
        );
        let held = work(&full, 1);
        assert_eq!(held.plan, Some(wire::NoteId("Plans/Count.md".into())));
        assert_eq!(held.after[0].tab, Some(wire::TabId(3)));
        let edition = |text: &str| {
            let item = Item::new("held:b", "b")
                .data(serde_json::json!({ "next": "b", "planFile": "b.md", "plan": text }));
            work_about(Audience::Full, &item).unwrap().plan_edition
        };
        assert!(edition("One").is_some());
        assert_ne!(edition("One"), edition("Two"));
        let landing = work(&full, 2);
        assert_eq!(landing.says, "testing · 2 left");
        assert_eq!(landing.progress.map(|p| (p.done, p.of)), Some((7, 8)));
        assert!(landing.failed);
        assert_eq!(landing.lands_by.as_deref(), Some("auto-merge"));
        assert_eq!(
            (landing.started, landing.ended),
            (Some(100_000), Some(160_000))
        );
        // Its tab's id may be another's since.
        assert_eq!(work(&full, 3).tab, None);

        let lost = Item::new("held:c", "c")
            .data(serde_json::json!({ "next": "c", "planName": "Plan - Gone" }));
        let why = |audience| work_about(audience, &lost).unwrap().no_plan;
        assert_eq!(
            why(Audience::Full).as_deref(),
            Some("Plan not found: Plan - Gone")
        );
        assert_eq!(why(Audience::Phone), None);

        // The phone keeps its own order, and is told of no note.
        let phone = sent(Audience::Phone);
        assert_eq!(phone.groups[0].title, "Landing");
        let held = phone.groups.iter().find(|g| g.title == "Blocked").unwrap();
        let held = held.items[0].work.clone().unwrap();
        assert_eq!((held.plan, held.page), (None, None));
        assert_eq!(held.after[0].plan, None);
        assert!(
            phone
                .groups
                .iter()
                .all(|g| g.items.iter().all(|i| i.ticket.is_none()))
        );
    }

    #[test]
    fn a_settings_next_value_is_no_work_of_autopilots() {
        let row = Item::new("setting:a", "A setting").data(serde_json::json!({ "next": "off" }));
        let view = View {
            id: crate::mission::settings_view::ID,
            title: "Settings".into(),
            data: crate::items::ViewData {
                items: vec![row],
                ..Default::default()
            },
            loaded: true,
        };
        let sent = view_of(Audience::Full, &view, None, Vec::new(), &|_, _| Vec::new());
        assert_eq!(sent.groups[0].items[0].work, None);
    }

    #[test]
    fn a_ticket_says_where_it_stands_and_who_and_what_is_on_it() {
        let issue = |id: &str, name: &str, kind: &str| {
            serde_json::json!({
                "identifier": id, "title": "A menu", "url": "", "priority": 2,
                "priorityLabel": "High", "updatedAt": "2026-10-01T00:00:00Z",
                "state": { "name": name, "type": kind }, "assignee": { "name": "Alex" },
            })
        };
        let tab = sources::TabInfo {
            id: TabId(7),
            index: 2,
            ticket_name: "ABC-1: A menu".into(),
            ..Default::default()
        };
        let issues = [
            issue("ABC-1", "Todo", "unstarted"),
            issue("ABC-2", "Ready for Review", "started"),
            issue("ABC-3", "Duplicate", "canceled"),
        ];
        let view = View {
            id: TICKETS,
            title: "Tickets".into(),
            data: crate::items::ViewData {
                items: linear::board_from(&issues, &[tab]),
                error: Some("Linear can't be reached".into()),
                answered_at: Some(5),
                ..Default::default()
            },
            loaded: true,
        };
        let mut sent = view_of(Audience::Full, &view, None, Vec::new(), &|_, _| Vec::new());
        assert_eq!(sent.read_at, Some(5), "kept while a look fails");
        assert_eq!(sent.line, "Linear · 2 open");
        let with_branch = |number, column, branch: &str| {
            let mut pr = board_pr(number, column, "", "");
            pr.data["pr"]["branch"] = branch.into();
            pr
        };
        let prs = [
            with_branch(41, "Merged", "alex/abc-2-first"),
            with_branch(42, "In review", "alex/abc-2-a-menu"),
            with_branch(43, "In review", "abc-1-a-menu"),
        ];
        prs_on(&mut sent, &prs);
        let items = sent.groups.into_iter().flat_map(|g| g.items);
        let stands: Vec<_> = items.map(|i| i.stands.unwrap()).collect();
        assert_eq!(
            stands[0],
            is::TicketStands {
                column: is::TicketColumn::Todo,
                status: "Todo".into(),
                priority: Some(is::TicketPriority::High),
                assignee: Some("Alex".into()),
                tab: Some(wire::TabId(7)),
                pr: None,
                updated_at: stands[0].updated_at,
            }
        );
        assert!(stands[0].updated_at.is_some());
        assert_eq!(stands[1].column, is::TicketColumn::InReview);
        assert_eq!(stands[1].pr, Some(wire::PrId("acme/web#42".into())));
        assert_eq!(stands[2].column, is::TicketColumn::Closed);
        assert_eq!(stands[2].status, "Duplicate");
    }

    #[test]
    fn the_notifications_that_need_you_are_the_unread() {
        let row = |id: &str, state, sidebar: &str| {
            Item::new(id, id)
                .state(state)
                .data(serde_json::json!({ "notice": { "sidebar": sidebar } }))
        };
        let items = vec![
            row("new", State::Active, "shown"),
            row("asks", State::Attention, "shown"),
            row("read", State::Attention, "read"),
            row("dismissed", State::Attention, "dismissed"),
            row("older", State::Attention, "older"),
        ];
        let view = View {
            id: crate::mission::notifications_view::ID,
            title: "Notifications".into(),
            data: crate::items::ViewData {
                items,
                ..Default::default()
            },
            loaded: true,
        };
        let sent =
            |view: &View| view_of(Audience::Full, view, None, Vec::new(), &|_, _| Vec::new());
        assert_eq!(sent(&view).needs_you, 2);
        assert_eq!(sent(&view).state, is::ItemState::NeedsYou);
        // Once those are read, none asks for you.
        let mut read = view;
        read.data.items.drain(..2);
        assert_eq!(sent(&read).needs_you, 0);
        assert_eq!(sent(&read).state, is::ItemState::Idle);
    }

    #[test]
    fn a_notification_says_what_became_of_it_as_the_terminals_row_does() {
        let states = [
            (Sidebar::Shown, is::InSidebar::Shown),
            (Sidebar::Dismissed, is::InSidebar::Dismissed),
            (Sidebar::Read, is::InSidebar::Read),
            (Sidebar::Older, is::InSidebar::Older),
        ];
        let row = |at: usize, sidebar: Sidebar| {
            let place = if at.is_multiple_of(2) {
                "#general"
            } else {
                "#ops"
            };
            let item = Item::new(format!("m{at}"), format!("Message {at}"));
            history::row_of(&crate::sidebar::history::Entry {
                source: "slack".into(),
                id: format!("m{at}"),
                at: 100 - at as i64,
                item: item.data(serde_json::json!({ "where": place })),
                sidebar,
                led_to: (at == 0).then(|| ("you went to tab 5".to_string(), 200)),
                replaced: false,
            })
        };
        let rows = (0..6).map(|at| row(at, states[at % 4].0)).collect();
        let view = View {
            id: crate::mission::notifications_view::ID,
            title: "Notifications".into(),
            data: crate::items::ViewData {
                items: history::grouped(rows, &Default::default(), true),
                ..Default::default()
            },
            loaded: true,
        };
        let sent = |audience| view_of(audience, &view, None, Vec::new(), &|_, _| Vec::new());
        for audience in [Audience::Full, Audience::Phone] {
            let sent = sent(audience);
            for (at, (_, stands)) in states.iter().enumerate() {
                let title = format!("Message {at}");
                let mut items = sent.groups[0].items.iter();
                let item = items.find(|i| i.title == title).unwrap();
                let notice = item.notice.as_ref().unwrap();
                assert_eq!(notice.sidebar, *stands);
                let led_to = (at == 0).then_some("you went to tab 5");
                assert_eq!(notice.led_to.as_deref(), led_to);
            }
        }
        // More than five are split by their channels, but on the phone.
        let parts = |audience| -> Vec<Option<String>> {
            let items = sent(audience).groups.remove(0).items;
            items.into_iter().map(|i| i.part).collect()
        };
        let (general, ops) = (Some("#general".to_string()), Some("#ops".to_string()));
        assert_eq!(
            parts(Audience::Full),
            [vec![general; 3], vec![ops; 3]].concat()
        );
        assert_eq!(parts(Audience::Phone), vec![None; 6]);
    }

    #[test]
    fn an_item_names_the_pr_or_the_ticket_it_is_about() {
        let pr = board_pr(41, "Draft", "", "");
        assert_eq!(pr_about(&pr), Some(wire::PrId("acme/web#41".into())));
        assert_eq!(ticket_about(&pr), None);
        let ticket =
            Item::new("i", "ABC-123 A menu").data(serde_json::json!({ "ticket": "ABC-123" }));
        assert_eq!(
            ticket_about(&ticket),
            Some(wire::TicketId("ABC-123".into()))
        );
        assert_eq!(pr_about(&ticket), None);
        let neither =
            Item::new("n", "A note").data(serde_json::json!({ "ticket": "", "pr": "#3" }));
        assert_eq!((pr_about(&neither), ticket_about(&neither)), (None, None));
    }

    #[test]
    fn a_stopped_autopilot_has_no_run() {
        assert_eq!(run_of(&serde_json::json!({ "on": false })), None);
        let board = serde_json::json!({
            "on": true, "note": "Plans", "slots": 2, "limit": 0.0, "pausedAt": 5,
            "paused": true, "tabs": [{ "tab": "@3", "column": "Working", "started": 7 }],
        });
        let run = run_of(&board).unwrap();
        assert_eq!((run.tabs_at_once, run.spend_limit), (2, None));
        assert_eq!(run.paused_at, Some(5000));
        assert_eq!(run.tabs[0].tab, wire::TabId(3));
        assert_eq!(run.weekly, None);
    }
}

//! Mission control's views, the notifications and the settings, as the
//! protocol gives them: the views from mission control's own
//! (`Server::mission_views`), grouped and counted as the phone lists them
//! (src/remote/views.rs), each item's state said by name.

use serde_json::Value;
use switchboard_protocol as wire;
use switchboard_protocol::action::{Choice, Offer};
use switchboard_protocol::state as is;
use switchboard_protocol::state::{Holds, Part as Followed};

use super::held::SOURCES_ANSWER;
use super::limits::Audience;
use super::state::{Now, pane_id, prompt_id, prompt_named, tab_id};
use super::{Frontends, FrontendsEvent};
use crate::items::{Item, State, Target};
use crate::mission::views::{self as mission_views, View};
use crate::mux::native::wire::Notice;
use crate::mux::part::Ctx;
use crate::mux::server::{Event, Server};
use crate::mux::{PaneId, TabId};
use crate::remote::views;
use crate::settings::{self, Setting};
use crate::sidebar::serve::Notices;
use crate::usage::charts::{self, Limit};
use crate::usage::serve::ViewKind;

/// How often the views nobody may have open are read for a frontend.
const MINUTE: std::time::Duration = std::time::Duration::from_secs(60);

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

fn limit_of(limit: &Limit) -> is::Limit {
    is::Limit {
        key: limit.key.clone(),
        name: limit.name.clone(),
        used: limit.used,
        resets_at: (limit.resets_at > 0).then_some(limit.resets_at * 1000),
        pace: limit.pace,
        state: if limit.used >= 100.0 {
            is::LimitState::Reached
        } else if views::limit_needs(limit) {
            is::LimitState::Near
        } else {
            is::LimitState::Fine
        },
    }
}

pub(crate) fn usage_of(view: &View) -> Option<is::Usage> {
    let model = charts::model_of(&view.data.items)?;
    let spenders = model.today.tabs.iter().filter(|t| t.spent > 0.0);
    Some(is::Usage {
        limits: model.limits.iter().map(limit_of).collect(),
        spent_today: model.today.total,
        spent_this_week: model.week.total,
        tabs: spenders
            .map(|t| is::Spender {
                tab: t.tab.map(wire::TabId),
                number: u32::try_from(t.index).ok().filter(|n| *n > 0),
                name: t.name.clone(),
                spent: t.spent,
            })
            .collect(),
    })
}

/// The Usage view's line: the fullest limit and what was spent today.
fn usage_line(usage: &is::Usage) -> String {
    let spent = format!("${:.2} today", usage.spent_today);
    let fullest = usage.limits.iter().max_by(|a, b| a.used.total_cmp(&b.used));
    match fullest {
        Some(l) => format!("{} {}% · {spent}", l.name, l.used.round() as i64),
        None => spent,
    }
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

fn setting_of(setting: &Setting) -> is::Setting {
    is::Setting {
        name: setting.key.clone(),
        category: setting.category.clone(),
        words: setting.label.clone(),
        detail: setting.description.clone(),
        kind: match (&setting.choices, &setting.typed) {
            (_, Some(_)) => is::SettingKind::Words,
            (Some(_), None) => is::SettingKind::OneOf,
            (None, None) => is::SettingKind::OnOff,
        },
        choices: choices_of(setting),
        value: match &setting.value {
            Value::Bool(on) => is::SettingValue::On(*on),
            other => is::SettingValue::Is(value_text(other)),
        },
        scope: if setting.scope.is_synced() {
            is::SettingScope::Everywhere
        } else {
            is::SettingScope::ThisComputer
        },
    }
}

/// A view with what can be done to it and to each of its items.
pub(crate) fn view_of(
    view: &View,
    holds: Option<is::ViewHolds>,
    offers: Vec<Offer>,
    item_offers: &dyn Fn(&Item) -> Vec<Offer>,
) -> is::View {
    let is_usage = view.id == crate::usage::usage_view::ID;
    let groups = if is_usage {
        Vec::new()
    } else {
        views::groups(view)
    };
    let needing = Server::needing_you(view);
    let limits_near = match &holds {
        Some(is::ViewHolds::Usage(usage)) => {
            let near = |l: &&is::Limit| l.state != is::LimitState::Fine;
            Some(usage.limits.iter().filter(near).count())
        }
        _ => None,
    };
    let needs_you = limits_near.unwrap_or(needing.len());
    let first = needing.first().copied();
    let first = first.or_else(|| groups.first().and_then(|g| g.items.first().copied()));
    is::View {
        id: wire::ViewId(view.key()),
        title: mission_views::bar_title(view).to_string(),
        line: match &holds {
            Some(is::ViewHolds::Usage(usage)) => usage_line(usage),
            _ if is_usage && !view.loaded => "Loading…".into(),
            _ => views::line(view),
        },
        needs_you: u32::try_from(needs_you).unwrap_or(u32::MAX),
        state: match first {
            _ if is_usage && needs_you > 0 => is::ItemState::NeedsYou,
            Some(item) if !is_usage => state_of(view.id, item),
            _ => is::ItemState::Idle,
        },
        groups: groups
            .into_iter()
            .map(|group| is::ItemGroup {
                title: group.title,
                items: group
                    .items
                    .into_iter()
                    .map(|item| is::Item {
                        id: wire::ItemId(item.id.clone()),
                        title: item.title.clone(),
                        detail: item.detail.clone(),
                        time: item.time,
                        state: state_of(view.id, item),
                        offers: item_offers(item),
                    })
                    .collect(),
            })
            .collect(),
        offers,
        standing: standing_of(view),
        holds,
    }
}

impl Server {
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
        let shown = self.views_for(audience);
        let goes_to = self.goes_to(audience);
        let mut views: Vec<is::View> = shown
            .iter()
            .map(|view| self.view_as_seen(view, &goes_to))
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

    fn view_as_seen(&mut self, view: &View, goes_to: &dyn Fn(TabId) -> Option<String>) -> is::View {
        let holds = if view.id == crate::usage::usage_view::ID {
            usage_of(view).map(is::ViewHolds::Usage)
        } else if view.id == crate::autopilot::mission_view::ID {
            let board = self.with(|a: &mut crate::autopilot::Autopilot, ctx| a.board(ctx));
            Some(is::ViewHolds::Autopilot {
                run: run_of(&board),
            })
        } else {
            None
        };
        view_of(view, holds, self.view_offers(view), &|item| {
            self.item_offers(view, item, goes_to)
        })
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

    pub(super) fn settings_part(&self) -> Vec<is::Setting> {
        settings::shown_settings().iter().map(setting_of).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        assert_eq!(setting_of(&one_of).kind, is::SettingKind::OneOf);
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

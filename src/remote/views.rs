//! Mission control's views on the phone (boards 185 to 187): which of
//! mission control's views the phone's panel lists, each one's items under
//! the groups mission control files them under, what needs you in it, and
//! which options of its menus the phone offers and how. The views are
//! mission control's own (`Server::mission_views`) and their options its
//! own (`Server::item_choices`, `view_acts::of`), never a copy of their
//! rules: this only sorts what they give into what the phone shows, as
//! plain data tested without a server, which the core protocol's frontends
//! are given (src/mux/frontends/views.rs, options.rs).
//!
//! An option is offered only when it needs nothing of the computer's
//! screen (`kind_of`): going to a tab is opening its channel, opening or
//! copying a link happens on the phone, and what runs on the computer
//! (`Kind::Run`) is a short list the server runs with no client
//! (`Server::mission_run`, `whole_run`), asked first on the phone where
//! mission control asks, or where it starts work in a tab. Reading in a
//! pane beside, the diff, peeking, answering, renaming, reminding, picking
//! a tab to send to and every other box of further choices are left out.

use crate::autopilot::Act;
pub use crate::autopilot::line::{PAUSE, RESUME};
use crate::items::Item;
use crate::mission::choices::{self, Do};
use crate::mission::view_acts::Whole;
use crate::mission::views::{self, View, ViewId};
use crate::mux::TabId;
use crate::usage::charts::Limit;
use crate::usage::sessions::LIMIT_FULL;

/// The views the phone lists, in its order, each while mission control
/// would list it for a client with no view kept in front, but Autopilot,
/// listed while autopilot is stopped too, as one kept in front is.
pub const SHOWN: [ViewId; 6] = [
    crate::mission::landing_view::ID,
    crate::autopilot::mission_view::ID,
    crate::mission::board_view::PRS,
    crate::mission::ci_view::ID,
    crate::mission::notifications_view::ID,
    crate::usage::usage_view::ID,
];

/// How many of the Notifications view's rows show before a day folds: a
/// phone's screenful.
pub const SCREENFUL: usize = 30;

/// What a tap on an option does on the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The tab's channel opened, by its Claude pane (`%<n>`).
    Go(String),
    /// The link opened on the phone.
    Open(String),
    /// The text copied on the phone.
    Copy(String),
    /// Run on the computer, asked first with the question when there is one.
    Run(Option<String>),
}

/// What the phone does with an option of an item's menu, `None` leaving
/// it out: `pane_of` gives a tab's Claude pane, the phone having a
/// channel only for a tab running Claude.
pub fn kind_of(act: &Do, label: &str, pane_of: &dyn Fn(TabId) -> Option<String>) -> Option<Kind> {
    match act {
        Do::GoTo(tab) => pane_of(*tab).map(Kind::Go),
        Do::Open(url) | Do::OpenCalendar(url) => Some(Kind::Open(url.clone())),
        Do::Copy(text) => Some(Kind::Copy(text.clone())),
        Do::PrMove { .. }
        | Do::Dismiss { .. }
        | Do::DismissAll(_)
        | Do::SlackDismiss(_)
        | Do::Autopilot(Act::Skip(_) | Act::Unskip(_)) => Some(Kind::Run(None)),
        // Asked in mission control; one whose question can't be put has
        // nothing to run.
        Do::PrLeave { .. } | Do::GoOnAnyway { .. } | Do::Autopilot(Act::Priority(..)) => {
            choices::question(act).map(|q| Kind::Run(Some(q)))
        }
        // Work started in a tab, which the phone asks about first.
        Do::TypeInto { .. } | Do::StartIn { .. } => Some(Kind::Run(Some(starts(label)))),
        // A view's own option, as the view says the phone takes it: done
        // on the phone, since only a client's mission runs one.
        Do::View { view, act, .. } => crate::mission::mission_view::of(*view)?
            .phone_kind(act)
            .filter(|kind| !matches!(kind, Kind::Run(_))),
        _ => None,
    }
}

/// What the phone does with an option of a view's own menu, as `kind_of`.
pub fn whole_kind(act: &Whole, label: &str) -> Option<Kind> {
    match act {
        Whole::Do(act) => kind_of(act, label, &|_| None),
        Whole::Refresh(_) => Some(Kind::Run(None)),
        _ => None,
    }
}

/// What the phone does with the Autopilot view's Pause (`pause`) or
/// Resume: Pause runs at once, Resume is asked first, as starting work is,
/// since it opens tabs again.
pub fn pause_kind(pause: bool) -> Kind {
    if pause {
        Kind::Run(None)
    } else {
        Kind::Run(Some(
            "Resume autopilot? It takes the next item up in a new tab.".into(),
        ))
    }
}

/// The Autopilot view's columns in the order the phone lists them (board
/// 200): what needs you first, then what moves, then what is done with.
pub const AUTOPILOT_ORDER: [&str; 7] = [
    "Waiting on you",
    "Working",
    "Landing",
    "Next up",
    "Blocked",
    "Landed",
    "Skipped",
];

/// The question an option that starts work in a tab asks on the phone:
/// its label, asked.
fn starts(label: &str) -> String {
    format!("{}?", label.trim_end_matches('…'))
}

/// A group of a view's items, as mission control files them: under a
/// heading, under a board's column, or under the group an item names.
#[derive(Debug, PartialEq)]
pub struct Group<'a> {
    pub title: String,
    pub items: Vec<&'a Item>,
}

/// A view's items in mission control's groups and order: a board's
/// columns in its order (the PR board; Autopilot's in the phone's,
/// `AUTOPILOT_ORDER`, its headings left out), else each heading and the items
/// after it, or each run of items naming the same group; a view's summary
/// (Autopilot's heading) left out, as the phone's list says it.
pub fn groups(view: &View) -> Vec<Group<'_>> {
    let items = view.data.items.iter().filter(|i| !views::is_summary(i));
    let columns = if view.id == crate::autopilot::mission_view::ID {
        Some(&AUTOPILOT_ORDER[..])
    } else {
        view.columns()
    };
    if let Some(columns) = columns {
        let rows: Vec<&Item> = items.filter(|i| !views::is_header(i)).collect();
        let mut out: Vec<Group> = columns
            .iter()
            .map(|c| Group {
                title: c.to_string(),
                items: rows
                    .iter()
                    .copied()
                    .filter(|i| i.group.as_deref() == Some(c))
                    .collect(),
            })
            .filter(|g| !g.items.is_empty())
            .collect();
        let rest: Vec<&Item> = rows
            .into_iter()
            .filter(|i| !columns.iter().any(|c| i.group.as_deref() == Some(c)))
            .collect();
        if !rest.is_empty() {
            out.push(Group {
                title: String::new(),
                items: rest,
            });
        }
        return out;
    }
    let mut out: Vec<Group> = Vec::new();
    for item in items {
        if views::is_header(item) {
            out.push(Group {
                title: item.title.clone(),
                items: Vec::new(),
            });
            continue;
        }
        let named = item.group.as_deref();
        let starts_one = match (out.last(), named) {
            (None, _) => true,
            (Some(g), Some(name)) => g.title != name && !g.items.is_empty(),
            (Some(_), None) => false,
        };
        if starts_one {
            out.push(Group {
                title: named.unwrap_or_default().to_string(),
                items: Vec::new(),
            });
        }
        if let Some(g) = out.last_mut() {
            if g.items.is_empty() && g.title.is_empty() {
                g.title = named.unwrap_or_default().to_string();
            }
            g.items.push(item);
        }
    }
    out.retain(|g| !g.items.is_empty());
    out
}

/// The line under a view's name in the panel's list: each group's count
/// and name, the first three, or its items' count when it has no groups,
/// or its words for having none.
pub fn line(view: &View) -> String {
    let all = groups(view);
    let named: Vec<String> = all
        .iter()
        .filter(|g| !g.title.is_empty())
        .take(3)
        .map(|g| format!("{} {}", g.items.len(), g.title.to_lowercase()))
        .collect();
    if !named.is_empty() {
        return named.join(" · ");
    }
    let n: usize = all.iter().map(|g| g.items.len()).sum();
    if n > 0 {
        return format!("{n} item{}", if n == 1 { "" } else { "s" });
    }
    let words = view
        .data
        .setup
        .as_deref()
        .or(view.data.empty.as_deref())
        .unwrap_or("Nothing here.");
    words.lines().next().unwrap_or_default().to_string()
}

/// Whether a limit needs you: as full as mission control marks it
/// (`LIMIT_FULL`), or filling at a pace that runs past it before it resets.
pub fn limit_needs(limit: &Limit) -> bool {
    limit.used >= LIMIT_FULL || limit.pace.is_some_and(|p| p > 100.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::items::{State, ViewData};
    use crate::mux::TabId;
    use serde_json::json;
    use std::path::PathBuf;

    fn view(id: ViewId, items: Vec<Item>) -> View {
        View {
            id,
            title: "View".into(),
            data: ViewData {
                items,
                ..ViewData::default()
            },
            loaded: true,
        }
    }

    #[test]
    fn the_screen_only_options_are_left_out() {
        let tab = TabId(4);
        let pane = |t: TabId| (t == tab).then(|| "%9".to_string());
        let none = |_| None;
        let left_out = [
            Do::ReadHere("https://x".into()),
            Do::Diff(tab),
            Do::Peek(tab),
            Do::Palette(tab),
            Do::Answer(tab),
            Do::Rename(tab),
            Do::TabStatus(tab),
            Do::ChooseTicket(tab),
            Do::Remind(tab),
            Do::OpenNote("a.md".into()),
        ];
        for act in left_out {
            assert_eq!(kind_of(&act, "x", &pane), None, "{act:?}");
        }
        assert_eq!(
            kind_of(&Do::GoTo(tab), "Go to tab 4", &pane),
            Some(Kind::Go("%9".into()))
        );
        assert_eq!(
            kind_of(&Do::GoTo(tab), "Go to tab 4", &none),
            None,
            "no channel for a tab with no Claude"
        );
        assert_eq!(
            kind_of(&Do::Copy("u".into()), "Copy its link", &none),
            Some(Kind::Copy("u".into()))
        );
    }

    #[test]
    fn what_asks_in_mission_control_or_starts_work_asks_on_the_phone() {
        let none = |_| None;
        let leave = Do::PrLeave {
            common: PathBuf::from("/r"),
            number: 93,
        };
        assert_eq!(
            kind_of(&leave, "Take it out of the merge queue", &none),
            Some(Kind::Run(Some("Take #93 out of the merge queue?".into())))
        );
        let ci = Do::TypeInto {
            tab: TabId(11),
            pane: crate::mux::PaneId(3),
            text: "/ci-loop".into(),
        };
        let kind = kind_of(&ci, "Start a CI loop on it in tab 11", &none).unwrap();
        assert_eq!(
            kind,
            Kind::Run(Some("Start a CI loop on it in tab 11?".into()))
        );
        let moved = Do::PrMove {
            common: PathBuf::from("/r"),
            number: 93,
            way: "down",
        };
        assert_eq!(
            kind_of(&moved, "Move it down", &none),
            Some(Kind::Run(None))
        );
        assert_eq!(
            whole_kind(&Whole::Refresh("ci"), "Read CI again now"),
            Some(Kind::Run(None))
        );
    }

    #[test]
    fn pause_runs_at_once_and_resume_asks_first() {
        assert_eq!(pause_kind(true), Kind::Run(None));
        let resume = pause_kind(false);
        assert!(
            matches!(&resume, Kind::Run(Some(q)) if q.starts_with("Resume autopilot?")),
            "{resume:?}"
        );
    }

    #[test]
    fn the_autopilot_view_lists_what_needs_you_first() {
        // As autopilot::view::items lists them: headings, the queue, then
        // its tabs from the least far along, every column once.
        let heading = |id: &str| Item::new(id, id).data(json!({ "header": true }));
        let mut items = vec![heading("header:autopilot:next")];
        let mut tabs = vec![heading("header:autopilot:tabs")];
        for c in crate::autopilot::view::COLUMNS {
            let item = Item::new(c, c).group(c);
            if c == "Next up" || c == "Blocked" {
                items.push(item);
            } else {
                tabs.push(item);
            }
        }
        items.extend(tabs);
        let v = view(crate::autopilot::mission_view::ID, items);
        let titles: Vec<String> = groups(&v).into_iter().map(|g| g.title).collect();
        assert_eq!(titles, AUTOPILOT_ORDER);
    }

    #[test]
    fn items_go_under_their_headings_and_columns() {
        let ci = view(
            crate::mission::ci_view::ID,
            views::ci_sections(&[
                Item::new("a", "#92").data(json!({"ci": {"state": "passing"}})),
                Item::new("b", "#90")
                    .state(State::Attention)
                    .data(json!({"ci": {"state": "failing"}})),
            ]),
        );
        let g = groups(&ci);
        assert_eq!(g.len(), 2);
        assert_eq!(g[0].title, "Failing");
        assert_eq!(g[0].items[0].id, "b");
        assert_eq!(g[1].title, "Passing");
        assert_eq!(line(&ci), "1 failing · 1 passing");
        let columns = crate::sources::prboard::COLUMNS;
        let prs = view(
            crate::mission::board_view::PRS,
            vec![
                Item::new("late", "#2").group(columns[columns.len() - 1]),
                Item::new("early", "#1").group(columns[0]),
            ],
        );
        let g = groups(&prs);
        assert_eq!(g[0].items[0].id, "early", "in the board's column order");
        assert_eq!(g[1].items[0].id, "late");
        let empty = View {
            data: ViewData {
                empty: Some("Nothing is landing.".into()),
                ..ViewData::default()
            },
            ..view(crate::mission::landing_view::ID, Vec::new())
        };
        assert_eq!(line(&empty), "Nothing is landing.");
    }

    #[test]
    fn a_full_limit_or_one_paced_past_it_needs_you() {
        let limit = |used: f64, pace: Option<f64>| Limit {
            key: "five_hour".into(),
            name: "5-hour".into(),
            used,
            resets_at: 0,
            pace,
            detail: None,
        };
        assert!(limit_needs(&limit(92.0, None)));
        assert!(limit_needs(&limit(40.0, Some(130.0))));
        assert!(!limit_needs(&limit(62.4, Some(80.0))));
    }
}

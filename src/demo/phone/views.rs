//! Mission control's views as the phone preview's panel lists them, made up:
//! each worked out by the code the server gives its own by
//! (`mux::frontends::making`), its menus' options with what each does.

use serde_json::{Value, json};
use switchboard_protocol::action::{Choice, Offer, names};
use switchboard_protocol::state as is;

use crate::items::{Item, State, ViewData};
use crate::mission::views::{View, ViewId, header};
use crate::mux::frontends::making;
use crate::remote::views::{self as away, PAUSE, RESUME};

/// What an option of a made-up menu does, and the action it is.
enum Act {
    /// The channel of the tab on this pane opened.
    Go(u32),
    Open(String),
    Copy(String),
    Run(&'static str),
    /// Asked first.
    Ask(&'static str),
}

/// An option as the server offers it (src/mux/frontends/options.rs).
fn offer(words: &str, act: &Act) -> Offer {
    let (action, need) = match act {
        Act::Go(pane) => ("go-to-tab", Some(("tab", pane.to_string()))),
        Act::Open(link) => ("open-link", Some(("link", link.clone()))),
        Act::Copy(text) => ("copy", Some(("text", text.clone()))),
        Act::Run(action) | Act::Ask(action) => (*action, None),
    };
    let choices = need.map(|(need, value)| {
        let choice = Choice {
            value,
            words: words.into(),
            detail: String::new(),
            group: None,
        };
        (need.to_string(), vec![choice])
    });
    Offer {
        action: action.into(),
        words: words.into(),
        allowed: true,
        why_not: None,
        asks: matches!(act, Act::Ask(_)),
        choices: choices.into_iter().collect(),
    }
}

/// A made-up view's item: its row and its menu's options, each its words
/// and what it does.
type MadeUp = (Item, Vec<(&'static str, Act)>);

/// Mission control's views as the phone's panel lists them (boards 185 to
/// 187), made up: Landing's train, queue and what landed, Autopilot's tabs,
/// the PR board's columns, CI's runs, the day's notifications and Usage, each with
/// options as the server offers them.
pub fn views(now_ms: i64) -> Vec<is::View> {
    let ago = |m: i64| now_ms - m * 60_000;
    let pr = |n: u32| format!("https://github.com/acme/web/pull/{n}");
    let go = Act::Go;
    let pr_options = |n: u32, pane: Option<u32>| -> Vec<(&'static str, Act)> {
        let mut out = Vec::new();
        if let Some(p) = pane {
            out.push(("Go to tab, where it is open", go(p)));
        }
        out.push(("Work on it in a new tab (wtpr)", Act::Ask("start-work")));
        out.push(("Open it in the browser", Act::Open(pr(n))));
        out.push(("Copy its link", Act::Copy(pr(n))));
        out
    };
    let landing: Vec<MadeUp> = vec![
        (header("train", "Train 14 · testing", 2), vec![]),
        (
            Item::new("q88", "#88 benchmark harness")
                .detail("tab 5 · 6 checks running")
                .state(State::Active)
                .time(ago(4)),
            vec![
                ("Open the PR", Act::Open(pr(88))),
                ("Copy its link", Act::Copy(pr(88))),
            ],
        ),
        (
            Item::new("q91", "#91 fork parity fixture")
                .detail("tab 7 · 6 checks running")
                .state(State::Active)
                .time(ago(4)),
            vec![
                ("Open the PR", Act::Open(pr(91))),
                ("Copy its link", Act::Copy(pr(91))),
            ],
        ),
        (header("queue", "In the queue", 2), vec![]),
        (
            Item::new("q93", "#93 stable note IDs")
                .detail("tab 2 · next train")
                .state(State::Active),
            vec![
                ("Go to tab 2", go(12)),
                (
                    "Move it down in the merge queue",
                    Act::Run("move-in-merge-queue"),
                ),
                ("Open the PR", Act::Open(pr(93))),
                ("Copy its link", Act::Copy(pr(93))),
                (
                    "Take it out of the merge queue",
                    Act::Ask("leave-merge-queue"),
                ),
            ],
        ),
        (
            Item::new("q94", "#94 full titles")
                .detail("tab 4 · after it")
                .state(State::Active),
            vec![
                (
                    "Move it up in the merge queue",
                    Act::Run("move-in-merge-queue"),
                ),
                (
                    "Take it out of the merge queue",
                    Act::Ask("leave-merge-queue"),
                ),
            ],
        ),
        (header("landed", "Landed today", 1), vec![]),
        (
            Item::new("q86", "#86 redraw timing")
                .detail("train 13 · merged 9:12")
                .time(ago(31)),
            vec![("Open the PR", Act::Open(pr(86)))],
        ),
    ];
    // Its items as mission control files them, Next up first; the phone
    // lists Waiting on you first (board 200).
    let autopilot: Vec<MadeUp> = vec![
        (
            Item::new("a3", "acme/web#51 FEAT: Pin a channel")
                .detail("1st")
                .group("Next up"),
            vec![
                (
                    "Skip its item: acme/web#51 FEAT: Pin a channel",
                    Act::Run("skip"),
                ),
                ("Move down (priority 3)", Act::Ask("set-priority")),
            ],
        ),
        (
            Item::new("a4", "BUG: Search keeps old results")
                .detail("2nd")
                .group("Next up"),
            vec![(
                "Skip its item: BUG: Search keeps old results",
                Act::Run("skip"),
            )],
        ),
        (
            Item::new("a5", "FEAT: Notes in the relay")
                .detail("after: Pin a channel")
                .group("Blocked"),
            vec![("Skip its item: FEAT: Notes in the relay", Act::Run("skip"))],
        ),
        (
            Item::new("a2", "planning")
                .detail("tab 1 · Monitor: fork parity")
                .state(State::Active)
                .group("Working"),
            vec![
                ("Go to tab 1", go(11)),
                ("Skip its item: planning", Act::Run("skip")),
            ],
        ),
        (
            Item::new("a1", "review PR 41")
                .detail("tab 6 · asks: which fixture?")
                .state(State::Attention)
                .group("Waiting on you"),
            vec![
                ("Go to tab 6", go(16)),
                ("Skip its item: review PR 41", Act::Run("skip")),
            ],
        ),
        (
            Item::new("a6", "stable note IDs")
                .detail("tab 2 · testing in train 14")
                .state(State::Active)
                .group("Landing"),
            vec![("Go to tab 2", go(12))],
        ),
        (
            Item::new("a7", "BUG: Gap under the composer")
                .detail("landed 9:12")
                .group("Landed"),
            vec![],
        ),
        (
            Item::new("a8", "FEAT: Copy a turn")
                .detail("skipped by you from autopilot's menu")
                .group("Skipped"),
            vec![("Take this item again", Act::Run("unskip"))],
        ),
    ];
    let prs: Vec<MadeUp> = vec![
        (
            Item::new("p41", "#41 review PR 41")
                .detail("tab 6 · 2 comments")
                .state(State::Attention)
                .group("Changes asked")
                .time(ago(60)),
            pr_options(41, Some(16)),
        ),
        (
            Item::new("p90", "#90 split the parser")
                .detail("yours · 1 reviewer")
                .group("In review")
                .time(ago(180)),
            pr_options(90, None),
        ),
        (
            Item::new("p87", "#87 theme the picker")
                .detail("asks your review")
                .group("In review")
                .time(ago(1440)),
            pr_options(87, None),
        ),
        (
            Item::new("p92", "#92 drop the old hook")
                .detail("tab 8 · checks passed")
                .group("Approved")
                .time(ago(20)),
            pr_options(92, Some(18)),
        ),
        (
            Item::new("p93", "#93 stable note IDs")
                .detail("tab 2 · 1st")
                .state(State::Active)
                .group("Landing"),
            pr_options(93, Some(12)),
        ),
    ];
    let ci_item = |id: &str, title: &str, detail: &str, state: &str, minutes: i64| {
        let tone = if state == "failing" {
            State::Attention
        } else {
            State::Idle
        };
        Item::new(id, title)
            .detail(detail)
            .state(tone)
            .time(ago(minutes))
            .data(json!({"ci": {"state": state}}))
    };
    let ci: Vec<MadeUp> = vec![
        (header("failing", "Failing", 1), vec![]),
        (
            ci_item(
                "c90",
                "#90 Clippy (Linux x86_64)",
                "split the parser · 1 of 6",
                "failing",
                3,
            ),
            vec![
                ("Start a CI loop on it in tab 11", Act::Ask("type-into-tab")),
                ("Go to tab 11, where it is open", go(11)),
                (
                    "Open the failing check in the browser",
                    Act::Open(pr(90) + "/checks"),
                ),
                ("Open the PR in the browser", Act::Open(pr(90))),
                ("Copy its link", Act::Copy(pr(90))),
            ],
        ),
        (header("running", "Running", 1), vec![]),
        (
            ci_item("c-train", "Train 14", "#88, #91 · 6 checks", "running", 4),
            vec![],
        ),
        (header("passing", "Passing", 2), vec![]),
        (
            ci_item("c92", "#92 drop the old hook", "6 of 6", "passing", 20),
            vec![("Open the PR in the browser", Act::Open(pr(92)))],
        ),
        (
            ci_item("c-main", "main", "after train 13", "passing", 31),
            vec![],
        ),
    ];
    let dismiss = || ("Dismiss it", Act::Run("dismiss"));
    let notifications: Vec<MadeUp> = vec![
        (header("today", "Today", 5), vec![]),
        (
            Item::new("n1", "CI failed on #90")
                .detail("Clippy (Linux x86_64)")
                .state(State::Attention)
                .time(ago(3)),
            vec![("Open the PR in the browser", Act::Open(pr(90))), dismiss()],
        ),
        (
            Item::new("n2", "Tab 6 asks")
                .detail("which fixture?")
                .state(State::Attention)
                .time(ago(9)),
            vec![("Go to tab 6", go(16)), dismiss()],
        ),
        (
            Item::new("n3", "#86 landed")
                .detail("train 13")
                .time(ago(31)),
            vec![dismiss()],
        ),
        (
            Item::new("n4", "Tab 8: handoff")
                .detail("your reminder came due")
                .state(State::Attention)
                .time(ago(60)),
            vec![("Go to tab 8", go(18)), dismiss()],
        ),
        (
            Item::new("n5", "Review asked on #87")
                .detail("theme the picker")
                .time(ago(1440)),
            vec![("Open it in the browser", Act::Open(pr(87))), dismiss()],
        ),
    ];
    let made = |id: ViewId,
                title: &str,
                rows: Vec<MadeUp>,
                acts: Vec<Offer>,
                holds: Option<is::ViewHolds>| {
        let view = View {
            id,
            title: title.to_string(),
            data: ViewData {
                items: rows.iter().map(|(i, _)| i.clone()).collect(),
                ..ViewData::default()
            },
            loaded: true,
        };
        let offers = |_: usize, item: &Item| -> Vec<Offer> {
            let row = rows.iter().find(|(i, _)| i.id == item.id);
            let options = row.into_iter().flat_map(|(_, options)| options);
            options.map(|(words, act)| offer(words, act)).collect()
        };
        making::view_of(making::Audience::Phone, &view, holds, acts, &offers)
    };
    let run = is::ViewHolds::Autopilot {
        run: making::run_of(&autopilot_run(now_ms, false)),
    };
    vec![
        made(
            crate::mission::landing_view::ID,
            "Landing",
            landing,
            vec![],
            None,
        ),
        made(
            crate::autopilot::mission_view::ID,
            "Autopilot",
            autopilot,
            vec![pilot_offer(false)],
            Some(run),
        ),
        made(
            crate::mission::board_view::PRS,
            "PRs",
            prs,
            vec![
                offer("Read every PR again now", &Act::Run("refresh")),
                offer(
                    "Open the PRs waiting on your review on GitHub",
                    &Act::Open("https://github.com/pulls/review-requested".into()),
                ),
            ],
            None,
        ),
        made(
            crate::mission::ci_view::ID,
            "CI",
            ci,
            vec![offer("Read CI again now", &Act::Run("refresh"))],
            None,
        ),
        made(
            crate::mission::notifications_view::ID,
            "Notifications",
            notifications,
            vec![],
            None,
        ),
        usage(now_ms),
    ]
}

/// The Autopilot view's Pause, or its Resume once `paused`, asked first.
pub fn pilot_offer(paused: bool) -> Offer {
    match paused {
        true => offer(RESUME, &Act::Ask(names::RESUME_AUTOPILOT)),
        false => offer(PAUSE, &Act::Run(names::PAUSE_AUTOPILOT)),
    }
}

/// What an option asked first asks: Resume its own question, another its
/// words, asked.
pub fn question_of(offer: &Offer) -> String {
    match away::pause_kind(false) {
        away::Kind::Run(Some(question)) if offer.action == names::RESUME_AUTOPILOT => question,
        _ => format!("{}?", offer.words),
    }
}

/// Autopilot's run as `Autopilot::board` answers it, made up:
/// three tabs at once, $4.10 of a $20 limit spent, done by about two
/// hours from now; paused since now when `paused`.
pub fn autopilot_run(now_ms: i64, paused: bool) -> Value {
    let done = crate::ui::when::stamp(now_ms + 2 * 3_600_000, &jiff::Zoned::now());
    json!({
        "on": true,
        "note": "Phone app",
        "paused": paused,
        "pausedAt": paused.then_some(now_ms / 1000),
        "away": false,
        "held": null,
        "limited": false,
        "weekly": null,
        "said": "",
        "slots": 3,
        "spent": 4.1,
        "limit": 20.0,
        "eta": if paused { String::new() } else { format!("done by about {done} · 7 left · 1 wait on you") },
        "columns": [["Next up", 2], ["Blocked", 1], ["Working", 1], ["Waiting on you", 1], ["Landing", 1], ["Landed", 1], ["Skipped", 1]],
        "landedToday": 1,
        "tabs": [],
    })
}

/// The Usage view, made up: the 5-hour limit filling past itself at its
/// pace, the week's comfortably, today's and the week's spend, and the
/// day's top tabs by spend, one of them closed since.
fn usage(now_ms: i64) -> is::View {
    use crate::usage::charts::{self, Limit, Model, SpanSpend, TabSpend};
    let now = now_ms.div_euclid(1000);
    let tab = |pane: Option<u32>, index: usize, name: &str, spent: f64| TabSpend {
        key: format!("tab:{index}"),
        tab: pane,
        index,
        name: name.into(),
        spent,
        ..TabSpend::default()
    };
    let limit = |key: &str, used: f64, left: i64, pace: Option<f64>| Limit {
        key: key.into(),
        name: crate::usage::sessions::limit_name(key),
        used,
        resets_at: now + left,
        pace,
        detail: None,
    };
    let model = Model {
        today: SpanSpend {
            total: 14.2,
            tabs: vec![
                tab(Some(15), 5, "Checkout page layout", 5.1),
                tab(Some(11), 1, "Migrate the orders table", 3.4),
                tab(None, 27, "Reword the pricing page", 2.6),
                tab(Some(13), 3, "Rate limit by token", 1.9),
                tab(Some(19), 9, "Flaky login test", 1.2),
            ],
            ..SpanSpend::default()
        },
        week: SpanSpend {
            total: 86.75,
            ..SpanSpend::default()
        },
        limits: vec![
            limit("five_hour", 62.0, 2 * 3600 + 600, Some(104.0)),
            limit("seven_day", 41.0, 3 * 86400, Some(57.0)),
        ],
        ..Model::default()
    };
    let view = View {
        id: crate::usage::usage_view::ID,
        title: "Usage".into(),
        data: ViewData {
            items: charts::items(vec![Item::new("spent", "$14.20 today")], &model),
            ..ViewData::default()
        },
        loaded: true,
    };
    let holds = making::usage_of(making::Audience::Phone, &view).map(is::ViewHolds::Usage);
    making::view_of(
        making::Audience::Phone,
        &view,
        holds,
        Vec::new(),
        &|_, _| Vec::new(),
    )
}

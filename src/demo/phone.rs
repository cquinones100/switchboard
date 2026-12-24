//! The phone app's made-up tabs, for `switchboard phone preview`
//! (`phone::preview`): Claude tabs in every group the sidebar has, given in
//! the core protocol by the same code the server gives its own by
//! (`mux::frontends::making`), each made a sidebar tab and placed, badged and
//! worded from it, and a few turns each. One waits on a question
//! with choices, one on a question that takes several, one finished with a
//! long reply in Markdown, one finished on a failure, one with images you
//! sent and a before and after its Claude showed with `look`, one with a
//! long conversation its channel loads as it is scrolled up; the rest
//! work, watch, loop, land or sit idle. Every name is made up, in the
//! demo's style (`acme/` repositories, people by first name).

use serde_json::{Value, json};
use switchboard_protocol as wire;
use switchboard_protocol::state::{self as is, Said, Who};

use crate::agent::Doing;
use crate::facts::{Checks, Landing, PrState};
use crate::mux::frontends::making::{self, Beside};
use crate::mux::{PaneId, TabId};
use crate::remote::tab_views;
use crate::sidebar::claude::{LoopRun, Scheduled, SessionRef, Turn};
use crate::sidebar::model::{MergeState, Rules, TabLoop, TabModel, TabState};

mod views;

pub use views::{autopilot_run, pilot_offer, question_of, views};

/// What a tab starts as: its pane's number, name, repository, branch, state
/// and what it waits on, what puts it in its group beyond its state (`shape`,
/// given now in ms), and its turns, oldest first, each `(who, text, images,
/// minutes ago)`.
struct Start {
    pane: u32,
    name: &'static str,
    repo: &'static str,
    branch: &'static str,
    state: TabState,
    wait: Option<&'static str>,
    minutes_ago: i64,
    prompt: Option<fn(PaneId) -> is::Prompt>,
    shape: fn(&mut TabModel, i64),
    turns: &'static [(&'static str, &'static str, &'static [&'static str], i64)],
}

/// A made-up tab as the preview has it by now.
#[derive(Clone)]
pub struct Tab {
    pub pane: PaneId,
    pub number: usize,
    pub name: String,
    pub repo: Option<String>,
    pub branch: Option<String>,
    pub state: TabState,
    /// In seconds, as the sidebar's.
    pub since: i64,
    pub wait: Option<String>,
    pub turn: Option<Turn>,
    pub doing: Option<Doing>,
    pub is_flagged: bool,
    /// When, in seconds, and what for.
    pub reminder: Option<(i64, String)>,
    pub prompt: Option<is::Prompt>,
    /// It asks something the app can't read (`form_screen`).
    pub asks_unread: bool,
    /// Every message of its conversation, oldest first.
    pub said: Vec<Said>,
}

const LONG_REPLY: &str = "## What changed\n\nThe rate limiter now keys on the **API token** rather than the client's address, so two services behind one proxy no longer share a budget.\n\n1. `limits.rs` reads the token from the `Authorization` header.\n2. A request with no token falls back to the address, as before.\n3. The budget is kept in Redis under `limit:<token>`, expiring after a minute.\n\n## Tests\n\n- `limits::a_token_has_its_own_budget`\n- `limits::no_token_falls_back_to_the_address`\n- `limits::the_budget_resets_after_a_minute`\n\nAll 214 tests pass. The load test held 1,200 requests a second with the p99 at 41 ms, against 38 ms before.\n\n```rust\nlet key = token.map_or_else(|| format!(\"limit:{addr}\"), |t| format!(\"limit:{t}\"));\nlet budget = Budget::new(settings.requests_per_minute.unwrap_or(DEFAULT_REQUESTS_PER_MINUTE), Duration::from_secs(settings.window_seconds.unwrap_or(60)), redis.clone(), metrics.counter(\"rate_limit\"));\n```\n\n| Route | Before | After | p99 | Budget key |\n| --- | --- | --- | --- | --- |\n| `/v1/orders/{order_id}/line_items` | 38 ms | 41 ms | 41 ms | `limit:<token>` |\n| `/v1/search?q=` | 22 ms | 23 ms | 25 ms | `limit:<address>` |\n\n## Left for you\n\nThe dashboards still group by address: Sam owns them, so I left a note in the PR rather than changing them.";

const TABS: &[Start] = &[
    Start {
        pane: 11,
        name: "Migrate the orders table",
        repo: "api",
        branch: "abc-142-orders-migration",
        state: TabState::Waiting,
        wait: Some("Bash: run the migration"),
        minutes_ago: 2,
        prompt: Some(migration_prompt),
        shape: plain,
        turns: &[
            (
                "you",
                "Move the orders table to the new schema and run it on staging.",
                &[],
                14,
            ),
            ("tool", "Read migrations/0042_orders.sql", &[], 13),
            ("tool", "Edit migrations/0043_orders_v2.sql", &[], 9),
            (
                "claude",
                "The migration is written: it copies the rows in batches of 5,000 and swaps the tables in one transaction. Ready to run it on staging.",
                &[],
                3,
            ),
        ],
    },
    Start {
        pane: 12,
        name: "Release checklist",
        repo: "web",
        branch: "abc-150-release",
        state: TabState::Waiting,
        wait: Some("AskUserQuestion"),
        minutes_ago: 6,
        prompt: Some(checks_prompt),
        shape: plain,
        turns: &[
            ("you", "Get the release branch ready to merge.", &[], 30),
            (
                "claude",
                "The branch is up to date with main. Before I merge it, which checks should run?",
                &[],
                6,
            ),
        ],
    },
    Start {
        pane: 13,
        name: "Rate limit by token",
        repo: "api",
        branch: "abc-131-rate-limit",
        state: TabState::Done,
        wait: None,
        minutes_ago: 4,
        prompt: None,
        shape: plain,
        turns: &[
            (
                "you",
                "Make the rate limiter key on the API token rather than the address.",
                &[],
                52,
            ),
            ("tool", "Edit src/limits.rs", &[], 40),
            ("tool", "Bash: cargo test", &[], 12),
            (
                "tool",
                "Bash: REDIS_URL=redis://127.0.0.1:6379/2 RATE_LIMIT_REQUESTS_PER_MINUTE=1200 RATE_LIMIT_WINDOW_SECONDS=60 cargo run --release --bin load-test -- --target http://127.0.0.1:8080/v1/orders/ord_7f3a9c2e/line_items --concurrency 64 --duration 120s --header \"Authorization: Bearer test_token_for_the_load_test\" --report target/load-test/rate-limit-by-token.json",
                &[],
                8,
            ),
            ("claude", LONG_REPLY, &[], 4),
        ],
    },
    Start {
        pane: 14,
        name: "Deploy the docs site",
        repo: "docs",
        branch: "abc-160-deploy",
        state: TabState::Done,
        wait: None,
        minutes_ago: 9,
        prompt: None,
        shape: plain,
        turns: &[
            ("you", "Deploy the docs site to production.", &[], 20),
            ("tool", "Bash: npm run deploy", &[], 11),
            (
                "tool",
                "Bash failed: Error: ENOENT: no such file or directory, open 'dist/sitemap.xml'",
                &[],
                10,
            ),
            (
                "claude",
                "API Error: 529 Overloaded. The deploy stopped after the build failed: dist/sitemap.xml was never written, since the sitemap step is skipped when NODE_ENV isn't set. Nothing was published.",
                &[],
                9,
            ),
        ],
    },
    Start {
        pane: 15,
        name: "Checkout page layout",
        repo: "web",
        branch: "abc-155-checkout",
        state: TabState::Done,
        wait: None,
        minutes_ago: 25,
        prompt: None,
        shape: plain,
        turns: &[
            (
                "you",
                "The total wraps under the button on a small phone, see these.",
                &["demo-checkout.svg", "demo-total.svg"],
                40,
            ),
            ("tool", "Edit src/checkout/Summary.tsx", &[], 33),
            (
                "tool",
                "Bash: switchboard look --before-after before.png after.png",
                &[],
                26,
            ),
            ("look", "", &["demo-before.svg", "demo-after.svg"], 26),
            (
                "claude",
                "Fixed: the total and the button sit in one row that wraps the button, not the total, under 360 pixels.",
                &[],
                25,
            ),
        ],
    },
    Start {
        pane: 16,
        name: "Search results paging",
        repo: "api",
        branch: "abc-138-paging",
        state: TabState::Working,
        wait: None,
        minutes_ago: 1,
        prompt: None,
        shape: |t, _| t.activity = Some("Run the search tests".into()),
        turns: &[
            (
                "you",
                "Page the search results by cursor instead of offset.",
                &[],
                18,
            ),
            ("tool", "Edit src/search/page.rs", &[], 7),
        ],
    },
    Start {
        pane: 17,
        name: "Wait for CI on the SDK bump",
        repo: "web",
        branch: "abc-147-sdk",
        state: TabState::Background,
        wait: None,
        minutes_ago: 3,
        prompt: None,
        shape: |t, _| {
            t.background = 1;
            t.monitors = vec!["CI on the SDK bump".into()];
        },
        turns: &[
            ("you", "Bump the SDK and wait for CI.", &[], 22),
            (
                "claude",
                "Pushed the bump; CI is running, I'll watch it.",
                &[],
                3,
            ),
        ],
    },
    Start {
        pane: 18,
        name: "Write the onboarding guide",
        repo: "docs",
        branch: "abc-162-onboarding",
        state: TabState::Background,
        wait: None,
        minutes_ago: 0,
        prompt: None,
        shape: |t, _| looping(t, "review", 2),
        turns: &[(
            "you",
            "Write a guide for a new teammate's first day, from Riley's notes.",
            &[],
            5,
        )],
    },
    Start {
        pane: 19,
        name: "Flaky login test",
        repo: "web",
        branch: "abc-129-flaky-login",
        state: TabState::Idle,
        wait: None,
        minutes_ago: 95,
        prompt: None,
        shape: |t, _| {
            t.pr_state = Some(PrState::Open);
            t.checks = Some(Checks {
                pass: 11,
                fail: 1,
                pending: 0,
            });
        },
        turns: &[
            (
                "you",
                "Why does the login test fail one run in ten?",
                &[],
                130,
            ),
            (
                "claude",
                "It waits for the redirect by a fixed 500 ms. I made it wait for the dashboard's heading instead; 200 runs passed.",
                &[],
                95,
            ),
        ],
    },
    Start {
        pane: 20,
        name: "Webhook retries",
        repo: "api",
        branch: "abc-121-webhooks",
        state: TabState::Idle,
        wait: None,
        minutes_ago: 240,
        prompt: None,
        shape: |t, _| {
            t.pr_state = Some(PrState::Open);
            t.merge = Some(MergeState::Queued);
            t.position = Some(2);
        },
        turns: &[
            ("you", "Retry a failed webhook with backoff.", &[], 300),
            (
                "claude",
                "Done: up to five tries, doubling from 30 seconds.",
                &[],
                240,
            ),
        ],
    },
    Start {
        pane: 21,
        name: "API reference typos",
        repo: "docs",
        branch: "abc-118-typos",
        state: TabState::Idle,
        wait: None,
        minutes_ago: 1500,
        prompt: None,
        shape: plain,
        turns: &[
            (
                "you",
                "Fix the typos Jordan found in the API reference.",
                &[],
                1560,
            ),
            ("claude", "Fixed all eleven.", &[], 1500),
        ],
    },
    Start {
        pane: 22,
        name: "Trust this folder",
        repo: "web",
        branch: "abc-166-storybook",
        state: TabState::Waiting,
        wait: Some("Waiting on your input"),
        minutes_ago: 12,
        prompt: None,
        shape: plain,
        turns: &[],
    },
    Start {
        pane: 23,
        name: "Run the load test",
        repo: "api",
        branch: "abc-171-load-test",
        state: TabState::Background,
        wait: None,
        minutes_ago: 7,
        prompt: None,
        shape: |t, _| {
            t.background = 1;
            t.shells = 1;
        },
        turns: &[
            ("you", "Run the load test against staging.", &[], 9),
            ("tool", "Bash: k6 run load/search.js", &[], 8),
            (
                "claude",
                "The load test runs for ten minutes; I'll read its numbers when it ends.",
                &[],
                7,
            ),
        ],
    },
    Start {
        pane: 24,
        name: "Fix the importer's lint",
        repo: "api",
        branch: "abc-173-importer-lint",
        state: TabState::Background,
        wait: None,
        minutes_ago: 2,
        prompt: None,
        shape: |t, _| looping(t, "ci", 1),
        turns: &[("you", "Get CI green on the importer.", &[], 15)],
    },
    Start {
        pane: 25,
        name: "Cache headers",
        repo: "web",
        branch: "abc-168-cache-headers",
        state: TabState::Background,
        wait: None,
        minutes_ago: 4,
        prompt: None,
        shape: |t, _| {
            t.pr_state = Some(PrState::Open);
            looping(t, "queue", 1);
        },
        turns: &[("you", "/queue-and-clean", &[], 6)],
    },
    Start {
        pane: 26,
        name: "Morning digest",
        repo: "docs",
        branch: "main",
        state: TabState::Background,
        wait: None,
        minutes_ago: 50,
        prompt: None,
        shape: |t, now_ms| {
            t.tab_loop = Some(TabLoop::Scheduled(Scheduled {
                prompt: "/digest".into(),
                at: now_ms + 10 * 60_000,
            }));
        },
        turns: &[("you", "/loop 1h /digest", &[], 120)],
    },
    Start {
        pane: 27,
        name: "Retry budget for exports",
        repo: "api",
        branch: "abc-170-export-retries",
        state: TabState::Idle,
        wait: None,
        minutes_ago: 1,
        prompt: None,
        shape: |t, _| {
            t.landing = Some(Landing {
                holding: true,
                line: 1,
            });
        },
        turns: &[("you", "Land it.", &[], 2)],
    },
    Start {
        pane: 28,
        name: "Billing banner copy",
        repo: "web",
        branch: "abc-164-banner",
        state: TabState::Background,
        wait: None,
        minutes_ago: 3,
        prompt: None,
        shape: |t, _| {
            t.merge = Some(MergeState::Merged);
            looping(t, "deploy", 1);
        },
        turns: &[("you", "Test the banner once it deploys.", &[], 20)],
    },
    Start {
        pane: 29,
        name: "Dark mode for emails",
        repo: "web",
        branch: "abc-158-dark-emails",
        state: TabState::Idle,
        wait: None,
        minutes_ago: 70,
        prompt: None,
        shape: |t, _| t.merge = Some(MergeState::Merged),
        turns: &[("claude", "Merged.", &[], 70)],
    },
    Start {
        pane: 30,
        name: "SSO follow-up",
        repo: "api",
        branch: "abc-175-sso",
        state: TabState::Idle,
        wait: None,
        minutes_ago: 30,
        prompt: None,
        shape: |t, now_ms| {
            t.remind_at = Some(now_ms / 1000 + 2 * 3600);
            t.remind_note = Some("after standup".into());
        },
        turns: &[("you", "Ask Sam about the SSO ticket.", &[], 35)],
    },
    Start {
        pane: LONG,
        name: "Port the billing exports",
        repo: "api",
        branch: "abc-181-billing-exports",
        state: TabState::Idle,
        wait: None,
        minutes_ago: 5,
        prompt: None,
        shape: plain,
        // Its turns are `long_conversation`'s.
        turns: &[],
    },
    Start {
        pane: STEPPED,
        name: "Theme picker",
        repo: "web",
        branch: "abc-188-theme-picker",
        state: TabState::Waiting,
        wait: Some("AskUserQuestion"),
        minutes_ago: 1,
        prompt: Some(|pane| theme_prompt(pane, 0, [None, None])),
        shape: plain,
        turns: &[
            ("you", "Add a theme picker to the settings page.", &[], 12),
            (
                "claude",
                "Before I build it, two questions about what it offers.",
                &[],
                1,
            ),
        ],
    },
    Start {
        pane: FORM,
        name: "Deploy the preview build",
        repo: "web",
        branch: "abc-201-preview-deploy",
        state: TabState::Waiting,
        wait: Some("deploy-tools: a form"),
        minutes_ago: 1,
        // A form of an MCP server's the app can't read, which only its
        // screen shows (`form_screen`).
        prompt: None,
        shape: plain,
        turns: &[
            ("you", "Deploy this branch's preview build.", &[], 5),
            (
                "claude",
                "The build is ready. deploy-tools asks where it should go.",
                &[],
                1,
            ),
        ],
    },
];

/// The pane of the tab showing a form the app can't read, whose screen the
/// preview draws (`form_screen`).
pub const FORM: u32 = 33;

pub use super::phone_screens::{FORM_PLACES, box_screen, form_screen};

/// The pane of the tab asking two questions at once, which the preview
/// steps over (`theme_prompt`).
pub const STEPPED: u32 = 32;

/// The questions `theme_prompt` asks: each one's name, its question and
/// its options, with no answer of your own, which the preview leaves out.
pub const THEME_QUESTIONS: [(&str, &str, &[&str]); 2] = [
    (
        "Colors",
        "Which colors should the picker offer first?",
        &["Warm", "Cool", "Both"],
    ),
    (
        "Size",
        "Which size should it open at?",
        &["Compact", "Roomy"],
    ),
];

/// A prompt of one question, `asked` telling it from another of the pane's.
fn prompt(pane: PaneId, asked: &str, question: &str, options: Vec<is::PromptOption>) -> is::Prompt {
    is::Prompt {
        id: wire::PromptId(format!("{}:{asked}", pane.0)),
        pane: wire::PaneId(pane.0),
        before_session: false,
        question: question.into(),
        options,
        on: None,
        several: false,
        words: None,
        steps: Vec::new(),
        showing: None,
        answers: Vec::new(),
    }
}

/// Options numbered from 1, each its words and its detail.
fn options(of: &[(&str, &str)]) -> Vec<is::PromptOption> {
    (1..)
        .zip(of)
        .map(|(number, (words, detail))| is::PromptOption {
            number,
            words: words.to_string(),
            detail: detail.to_string(),
            ticked: None,
        })
        .collect()
}

/// A prompt of two questions as the server reads one, on step `shown` (the
/// two questions, then Submit's review), with the option chosen for each
/// so far, which is the cursor's on a step already answered.
pub fn theme_prompt(pane: PaneId, shown: usize, answers: [Option<u32>; 2]) -> is::Prompt {
    let step = |name: &str, answered: bool, submits: bool| is::Step {
        name: name.into(),
        answered,
        submits,
    };
    let asked = THEME_QUESTIONS.iter().zip(answers);
    let mut steps: Vec<is::Step> = asked
        .clone()
        .map(|((name, ..), a)| step(name, a.is_some(), false))
        .collect();
    steps.push(step("Submit", false, true));
    let given = answers.map(|a| a.unwrap_or(0));
    let id = format!("demo-theme-{shown}-{}-{}", given[0], given[1]);
    let on_step = |p: is::Prompt| is::Prompt {
        steps: steps.clone(),
        showing: u32::try_from(shown).ok(),
        ..p
    };
    let Some((_, question, labels)) = THEME_QUESTIONS.get(shown) else {
        let review = (0..).zip(asked).map(|(i, ((_, question, labels), a))| {
            let label = a.and_then(|a| labels.get(a as usize - 1));
            is::Given {
                question: question.to_string(),
                answer: label.map(|l| l.to_string()),
                step: Some(i),
            }
        });
        let ends = options(&[("Submit answers", ""), ("Cancel", "")]);
        return on_step(is::Prompt {
            answers: review.collect(),
            ..prompt(pane, &id, "Review your answers", ends)
        });
    };
    let labels: Vec<(&str, &str)> = labels.iter().map(|l| (*l, "")).collect();
    on_step(is::Prompt {
        on: Some(is::PromptPlace::Option {
            number: answers[shown].unwrap_or(1),
        }),
        ..prompt(pane, &id, question, options(&labels))
    })
}

/// The pane of the tab with a long conversation, which its channel loads a
/// screen of turns at a time as it is scrolled up (`conversation`).
const LONG: u32 = 31;

/// How many turns the long conversation has.
const LONG_TURNS: usize = 64;

/// A message, with no place in its conversation yet (`placed`).
pub fn said(who: Who, text: impl Into<String>, at: i64) -> Said {
    Said {
        place: 0,
        who,
        text: text.into(),
        pictures: Vec::new(),
        at: Some(at),
        queued: false,
    }
}

/// Each message at its place in the conversation: its place in the list.
fn placed(mut said: Vec<Said>) -> Vec<Said> {
    for (place, message) in (0..).zip(&mut said) {
        message.place = place;
    }
    said
}

/// A long made-up conversation, oldest first: `LONG_TURNS` turns, each
/// your ask, a few tool calls and Claude's reply, ending five minutes ago.
fn long_conversation(now_ms: i64) -> Vec<Said> {
    const FILES: &[&str] = &[
        "exports/csv.rs",
        "exports/schedule.rs",
        "billing/invoice.rs",
        "billing/tax.rs",
    ];
    let mut out = Vec::new();
    for turn in 0..LONG_TURNS {
        let ago = ((LONG_TURNS - turn) * 4 + 1) as i64;
        let at = |m: i64| now_ms - m * 60_000;
        let file = FILES[turn % FILES.len()];
        let n = turn + 1;
        let asked =
            format!("Step {n}: port the next piece of the billing export, starting from {file}.");
        out.push(said(Who::You, asked, at(ago)));
        for (i, tool) in [
            format!("Read {file}"),
            format!("Edit {file}"),
            "Bash: cargo test exports".to_string(),
        ]
        .into_iter()
        .enumerate()
        {
            out.push(said(Who::Tool, tool, at(ago) + 20_000 * (i as i64 + 1)));
        }
        let done = format!(
            "Step {n} is done: {file} now writes the export's rows in the new format, and the tests for it pass."
        );
        out.push(said(Who::Claude, done, at(ago - 2)));
    }
    placed(out)
}

/// A tab nothing but its state places.
fn plain(_: &mut TabModel, _: i64) {}

/// A tab between turns running a loop's work (`review`, `ci`, `queue`,
/// `deploy`) on its round.
fn looping(t: &mut TabModel, kind: &'static str, round: usize) {
    t.background = 1;
    t.tab_loop = Some(TabLoop::Run(LoopRun { kind, round }));
}

fn migration_prompt(pane: PaneId) -> is::Prompt {
    let choices = options(&[
        ("Yes", "Runs migrations/0043_orders_v2.sql against staging."),
        ("Yes, and don't ask again for migrations", ""),
        ("No, and tell Claude what to do differently", ""),
    ]);
    let question = "Run the migration on the staging database?";
    is::Prompt {
        words: Some(3),
        ..prompt(pane, "demo-migration", question, choices)
    }
}

fn checks_prompt(pane: PaneId) -> is::Prompt {
    let mut choices = options(&[
        ("Unit tests", ""),
        ("End-to-end tests", "The browser suite, about 12 minutes."),
        ("Lighthouse", ""),
        ("Type something.", ""),
    ]);
    for option in &mut choices {
        option.ticked = Some(option.number == 1);
    }
    let question = "Which checks should run before the merge?";
    is::Prompt {
        several: true,
        words: Some(4),
        ..prompt(pane, "demo-checks", question, choices)
    }
}

/// A question asked by a tab the preview's "Start waiting" button wakes,
/// its id made from `n` so each is a new one.
pub fn new_prompt(pane: PaneId, n: u64) -> is::Prompt {
    let choices = options(&[
        ("Yes", ""),
        ("Not yet", "Leaves the branch as it is, unpushed."),
        ("No, and tell Claude what to do differently", ""),
    ]);
    is::Prompt {
        words: Some(3),
        ..prompt(
            pane,
            &format!("demo-asked-{n}"),
            "Open a PR for this branch?",
            choices,
        )
    }
}

/// What a made-up Claude says when a turn it was working on ends.
pub const REPLY: &str =
    "Done. I made the change, ran the tests (all passing) and left the branch ready for review.";

/// The made-up tabs, `now_ms` being now.
pub fn tabs(now_ms: i64) -> Vec<Tab> {
    let made = TABS.iter().enumerate().map(|(i, t)| {
        let last = |by: &str| t.turns.iter().rev().find(|(who, ..)| *who == by);
        let reply = last("claude").map(|(_, reply, ..)| reply.to_string());
        let pane = PaneId(t.pane);
        // What its start sets a reminder for.
        let mut shaped = TabModel::new(TabId(t.pane), i + 1, t.name);
        (t.shape)(&mut shaped, now_ms);
        Tab {
            pane,
            number: i + 1,
            name: t.name.into(),
            repo: Some(t.repo.into()),
            branch: Some(t.branch.into()),
            state: t.state,
            since: (now_ms - t.minutes_ago * 60_000) / 1000,
            wait: t.wait.map(str::to_string),
            turn: last("you").map(|(_, text, _, ago)| Turn {
                prompt: text.to_string(),
                reply,
                at: Some(now_ms - ago * 60_000),
                ..Turn::default()
            }),
            doing: doing_of(t.pane, now_ms),
            is_flagged: false,
            reminder: shaped.remind_at.zip(shaped.remind_note),
            prompt: t.prompt.map(|p| p(pane)),
            asks_unread: t.pane == FORM,
            said: match t.pane {
                LONG => long_conversation(now_ms),
                _ => turns_of(t, i + 1, now_ms),
            },
        }
    });
    made.collect()
}

/// A tab's first messages.
fn turns_of(start: &Start, number: usize, now_ms: i64) -> Vec<Said> {
    let messages = start.turns.iter().map(|(who, text, images, ago)| {
        let who = match *who {
            "you" => Who::You,
            "tool" => Who::Tool,
            "look" => Who::Showed,
            _ => Who::Claude,
        };
        // A look of two is a before and after.
        let is_look = who == Who::Showed;
        let titles = ["Before", "After"].map(|what| crate::ui::pictures::titled(number, what));
        let pictures = images.iter().zip(titles).map(|(image, title)| is::Picture {
            id: wire::PictureId(image.to_string()),
            title: if is_look { title } else { String::new() },
        });
        let text = if is_look {
            "Showed a before and after"
        } else {
            text
        };
        Said {
            pictures: pictures.collect(),
            ..said(who, text, now_ms - ago * 60_000)
        }
    });
    placed(messages.collect())
}

impl Tab {
    /// A message added to its conversation, and its last turn set to it.
    pub fn say(&mut self, message: Said) {
        let prompt = match message.who {
            Who::You => message.text.clone(),
            _ => self.turn.take().map(|t| t.prompt).unwrap_or_default(),
        };
        self.turn = Some(Turn {
            prompt,
            reply: (message.who == Who::Claude).then(|| message.text.clone()),
            at: message.at,
            ..Turn::default()
        });
        self.said.push(message);
        self.said = placed(std::mem::take(&mut self.said));
    }

    /// Its conversation's last turns, or those before `before`: the messages,
    /// where they start and whether any come before.
    pub fn window(&self, before: Option<u64>) -> (Vec<Said>, u64, bool) {
        let end = before.map_or(self.said.len(), |b| (b as usize).min(self.said.len()));
        let starts_a_turn = |m: &Said| match m.who {
            Who::You | Who::Task => true,
            Who::Tab { .. } => !m.queued,
            _ => false,
        };
        let starts: Vec<usize> = (0..end).filter(|i| starts_a_turn(&self.said[*i])).collect();
        let first = starts.len().checked_sub(crate::remote::turns::TURNS);
        let from = first.map_or(0, |i| starts[i]);
        (self.said[from..end].to_vec(), from as u64, from > 0)
    }

    /// As the sidebar models it: from its state, wait, flag and reminder,
    /// and, while its state is the one it started in, what put it in its
    /// group then.
    fn model(&self, now_ms: i64) -> TabModel {
        let mut m = TabModel::new(TabId(self.pane.0), self.number, &self.name);
        m.state = self.state;
        m.claude = Some(SessionRef::default());
        m.claude_pane = Some(self.pane);
        m.since = Some(self.since);
        m.wait = self.wait.clone();
        m.turn = self.turn.clone();
        m.doing = self.doing.clone();
        m.repo_dir = self.repo.as_ref().map(|r| format!("~/code/{r}").into());
        let start = TABS.iter().find(|t| t.pane == self.pane.0);
        if let Some(start) = start.filter(|t| t.state == self.state) {
            (start.shape)(&mut m, now_ms);
        }
        m.pinned = self.is_flagged;
        let (at, note) = self.reminder.clone().unzip();
        m.remind_at = at;
        m.remind_note = note;
        m
    }

    /// Its directory, as `places` takes it.
    pub fn dir(&self) -> Option<String> {
        self.repo.as_ref().map(|repo| format!("~/code/{repo}"))
    }
}

/// The tabs' part, in the sidebar's groups and order.
pub fn tabs_held(tabs: &[Tab], now_ms: i64) -> is::Holds {
    let rules = Rules {
        now_ms,
        reminders: true,
        build_failing: true,
        waits: true,
    };
    let models: Vec<TabModel> = tabs.iter().map(|t| t.model(now_ms)).collect();
    let staged: Vec<_> = crate::remote::drawer::staged(&models, &rules)
        .into_iter()
        .map(|(stage, tab)| (stage, tab.clone()))
        .collect();
    making::tabs_of(staged.iter().collect(), &rules, |model| {
        let pane = model.id.0;
        let tab = tabs.iter().find(|t| t.pane.0 == pane);
        Beside {
            is_wait_seen: true,
            directory: tab.and_then(Tab::dir),
            branch: tab.and_then(|t| t.branch.clone()),
            pr: made_up_pr(pane).map(|(facts, _)| pr_id(&facts)),
            ticket: made_up_ticket(pane).map(|(t, _)| wire::TicketId(t.arg())),
            note: made_up_note(pane).map(|(note, _)| wire::NoteId(note.into())),
            panes: vec![wire::PaneId(pane)],
        }
    })
}

/// The tabs' Claude panes.
pub fn panes_held(tabs: &[Tab]) -> Vec<is::Pane> {
    let panes = tabs.iter().map(|t| is::Pane {
        id: wire::PaneId(t.pane.0),
        tab: wire::TabId(t.pane.0),
        program: "claude".into(),
        directory: t.dir(),
        runs_claude: true,
        address: None,
        prompt: t.prompt.as_ref().map(|p| p.id.clone()),
        // A working tab with no question takes Stop.
        can_stop: t.state == TabState::Working && t.prompt.is_none(),
        asks_unread: t.asks_unread,
        page: None,
        shown: Vec::new(),
        commands: Vec::new(),
    });
    panes.collect()
}

/// The made-up places a tab can be opened in, as `remote::places` lists
/// them asked from `here` (a tab's directory, none from the drawer, which
/// stands for the home): the one picked last, the one you are in, the
/// tabs', the sessions' and the home, each once.
pub fn places(here: Option<&str>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for place in ["~/code/api"]
        .into_iter()
        .chain(Some(here.unwrap_or("~")))
        .chain(["~/code/web", "~/code/docs", "~/scratch", "~"])
    {
        if !out.iter().any(|p| p == place) {
            out.push(place.to_string());
        }
    }
    out
}

/// The made-up repository a place is in, for a tab opened there: the
/// folder under `~/code`, none elsewhere.
pub fn repo_of(place: &str) -> Option<&str> {
    place.strip_prefix("~/code/")?.split('/').next()
}

/// A made-up tab just opened in a place's repository (`repo`, none for a
/// directory outside one) on `pane`, its Claude working on `prompt`.
pub fn opened_tab(
    pane: PaneId,
    number: usize,
    repo: Option<&str>,
    prompt: &str,
    now_ms: i64,
) -> Tab {
    let prompt = prompt.trim();
    let is_asked = !prompt.is_empty();
    let mut tab = Tab {
        pane,
        number,
        name: match is_asked {
            true => prompt.chars().take(40).collect(),
            false => "new Claude".into(),
        },
        repo: repo.map(str::to_string),
        branch: repo.map(|_| "main".into()),
        state: match is_asked {
            true => TabState::Working,
            false => TabState::Idle,
        },
        since: now_ms / 1000,
        wait: None,
        turn: None,
        doing: None,
        is_flagged: false,
        reminder: None,
        prompt: None,
        asks_unread: false,
        said: Vec::new(),
    };
    if is_asked {
        tab.say(said(Who::You, prompt, now_ms));
    }
    tab
}

fn pr_id(facts: &crate::facts::PrFacts) -> wire::PrId {
    wire::PrId(format!("{}#{}", facts.repo, facts.number))
}

/// The made-up PR of a tab with one, as the lookups would hold it, and
/// the PR view's copy with its description and checks.
fn made_up_pr(pane: u32) -> Option<(crate::facts::PrFacts, Value)> {
    let (number, title, fail, pending, review) = match pane {
        11 => (
            142,
            "Move the orders table to the new schema",
            1,
            0,
            "CHANGES_REQUESTED",
        ),
        13 => (131, "Rate limit by token", 0, 1, "REVIEW_REQUIRED"),
        _ => return None,
    };
    let facts = crate::facts::PrFacts {
        number,
        title: title.into(),
        head: String::new(),
        draft: false,
        repo: "acme/api".into(),
        url: format!("https://github.com/acme/api/pull/{number}"),
        state: PrState::Open,
        merge: None,
        checks: Some(Checks {
            pass: 4,
            fail,
            pending,
        }),
        review_decision: Some(review.into()),
        additions: 120,
        deletions: 40,
    };
    let check = |name: &str, status: &str, conclusion: &str| json!({ "__typename": "CheckRun", "name": name, "status": status, "conclusion": conclusion });
    let mut checks = vec![
        check("Formatting", "COMPLETED", "SUCCESS"),
        check("Lint", "COMPLETED", "SUCCESS"),
        check("Build", "COMPLETED", "SUCCESS"),
        check("Docs", "COMPLETED", "SUCCESS"),
    ];
    if fail > 0 {
        checks.push(check("Tests (Linux)", "COMPLETED", "FAILURE"));
    }
    if pending > 0 {
        checks.push(check("Tests (macOS)", "IN_PROGRESS", ""));
    }
    let copy = json!({
        "number": number,
        "body": format!("{title}, in batches, so a large table never holds a lock for long.\n\n## Before this PR\n\nThe table was copied in one statement.\n\n```mermaid\nflowchart LR\n  A[Old table] -->|copy in batches| B[New table]\n  B --> C{{Counts match?}}\n  C -->|yes| D[Swap]\n  C -->|no| A\n```\n\nSee the [runbook](https://example.com/runbook)."),
        "last": { "nodes": [{ "commit": { "statusCheckRollup": { "contexts": { "nodes": checks } } } }] },
    });
    Some((facts, copy))
}

/// The made-up ticket of a tab with one, as the ticket view last read it.
fn made_up_ticket(pane: u32) -> Option<(crate::tickets::Ticket, Value)> {
    let (id, title) = match pane {
        11 => ("ABC-142", "Orders table migration"),
        12 => ("ABC-150", "Release checklist for 2.4"),
        _ => return None,
    };
    let issue = json!({
        "identifier": id,
        "title": title,
        "url": format!("https://linear.app/acme/issue/{id}"),
        "description": format!("## Today\n\n{title} is done by hand.\n\n## What to build\n\n- Script it\n- Keep the old path working"),
        "state": { "name": "In Progress", "type": "started" },
    });
    Some((crate::tickets::Ticket::Linear(id.into()), issue))
}

/// The tool call a made-up working tab is on.
fn doing_of(pane: u32, now_ms: i64) -> Option<Doing> {
    (pane == 16).then(|| Doing {
        tool: "Bash".into(),
        arg: "cargo test search::page -- --nocapture".into(),
        since: now_ms / 1000 - 40,
        call: String::new(),
    })
}

/// The made-up note of a tab with one, its file's name and its text.
fn made_up_note(pane: u32) -> Option<(&'static str, &'static str)> {
    match pane {
        11 | 14 => Some((
            "plans/Plan - Orders Migration.md",
            "# Plan - Orders Migration\n\n## Steps\n\n- [x] Write the migration\n- [x] Batch the copy\n- [ ] Run it on staging\n- [ ] Swap the tables\n\n## Links\n\n- [the runbook](https://example.com/runbook)\n",
        )),
        _ => None,
    }
}

/// The panes of the tabs with something made up beside them.
fn with<T>(of: fn(u32) -> Option<T>) -> impl Iterator<Item = T> {
    TABS.iter().filter_map(move |t| of(t.pane))
}

/// Read again on the computer a moment ago.
fn just_read() -> is::Read {
    is::Read {
        at: Some(crate::util::now_ms()),
        ..making::NOT_READ
    }
}

/// The tabs' PRs, each whole.
pub fn prs() -> Vec<is::WholePr> {
    let whole = with(made_up_pr).map(|(facts, copy)| {
        let read = tab_views::read_pr(Some(&facts), None);
        let checks = tab_views::checks_named(&read, Some(&copy)).into_iter();
        is::WholePr {
            pr: making::pr_of(pr_id(&facts).0, &read, true, just_read()),
            checks: checks.map(making::check_of).collect(),
            text: copy["body"].as_str().map(str::to_string),
        }
    });
    whole.collect()
}

/// The tabs' tickets, each whole.
pub fn tickets() -> Vec<is::WholeTicket> {
    let whole = with(made_up_ticket)
        .map(|(ticket, issue)| making::ticket_of(&ticket, Some(&issue), just_read()));
    whole.collect()
}

/// The tabs' notes, each whole.
pub fn notes() -> Vec<is::WholeNote> {
    let mut notes: Vec<is::WholeNote> = Vec::new();
    for (note, text) in with(made_up_note) {
        if notes.iter().all(|n| n.note.id.0 != note) {
            notes.push(is::WholeNote {
                note: making::note_of(note, text, None),
                text: text.into(),
            });
        }
    }
    notes
}

/// The images the made-up turns name: drawings of a phone's screen, in SVG.
pub fn image(name: &str) -> Option<String> {
    let (title, line) = match name {
        "demo-checkout.svg" => ("Checkout", "Total $48.20 wraps"),
        "demo-total.svg" => ("Order summary", "Pay now ⟶"),
        "demo-before.svg" => ("Order summary", "Total $48.20 wraps"),
        "demo-after.svg" => ("Order summary", "Total $48.20 · Pay"),
        _ => return None,
    };
    Some(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="600" viewBox="0 0 300 600"><rect width="300" height="600" rx="28" fill="#1d2030"/><rect x="20" y="40" width="260" height="40" rx="8" fill="#2c3147"/><text x="34" y="66" fill="#e6e6f0" font-family="sans-serif" font-size="18">{title}</text><rect x="20" y="110" width="260" height="300" rx="8" fill="#262a3d"/><rect x="20" y="440" width="260" height="56" rx="12" fill="#5f9fd7"/><text x="40" y="474" fill="#11121a" font-family="sans-serif" font-size="18">{line}</text></svg>"##
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every group the sidebar has, and each case the issue names.
    #[test]
    fn the_tabs_cover_every_state_and_case() {
        const NOW: i64 = 1_000_000_000;
        let made = tabs(NOW);
        let is::Holds::Tabs { tabs, .. } = tabs_held(&made, NOW) else {
            panic!("the tabs' part");
        };
        use is::ClaudeState::*;
        for state in [Waiting, Done, Working, Background, Idle] {
            assert!(tabs.iter().any(|t| t.claude == state), "{state:?}");
        }
        for stage in &crate::sidebar::model::SETTABLE[..14] {
            let key = stage.key();
            assert!(tabs.iter().any(|t| t.group == key), "{key}");
        }
        assert!(tabs.iter().any(|t| t.says == "waiting on 1 shell"));
        assert!(tabs.iter().any(|t| t.says == "in merge queue at 2"));
        let prompts = || made.iter().filter_map(|t| t.prompt.as_ref());
        assert!(prompts().any(|p| p.several) && prompts().any(|p| !p.several));
        let asks_unread = |p: &is::Pane| p.asks_unread && p.prompt.is_none();
        assert!(panes_held(&made).iter().any(asks_unread));
        let messages = || made.iter().flat_map(|t| &t.said);
        let looks = messages().filter(|m| m.who == Who::Showed);
        let titles: Vec<&str> = looks
            .flat_map(|m| &m.pictures)
            .map(|p| p.title.as_str())
            .collect();
        assert_eq!(titles, ["tab-5 Before", "tab-5 After"]);
        for picture in messages().flat_map(|m| &m.pictures) {
            assert!(image(&picture.id.0).is_some(), "{picture:?}");
        }
        // Needs you first.
        assert_eq!(tabs[0].group, "needs");
        let is_first = |t: &&is::Tab| t.group == "needs";
        let first = tabs.iter().take_while(is_first).count();
        assert_eq!(first, tabs.iter().filter(is_first).count());
    }

    #[test]
    fn a_long_conversation_is_read_a_window_at_a_time() {
        let tabs = tabs(1_000_000_000);
        let long = tabs.iter().find(|t| t.pane.0 == LONG).unwrap();
        let (last, from, earlier) = long.window(None);
        assert!(earlier && last[0].place == from && last[0].who == Who::You);
        let (before, ..) = long.window(Some(from));
        assert_eq!(before.last().unwrap().place + 1, from);
    }
}

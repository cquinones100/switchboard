//! The Landing view (`MissionView`): what is landing in each repository,
//! its landing queue or merge queue, and which tabs have them, from the
//! Landing source; there only while something lands, or while a client
//! has it in front. Each landing a row of stage cells, its way's columns,
//! the chosen one's detail under the board and its last output behind `i`
//! on a narrow screen; each row's menu moves it in its queue, takes it out
//! or goes to its tab.

use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use std::path::PathBuf;

use serde_json::Value;

use super::choices::{Choice, Ctx, Do, choice, text};
use super::mission_view::{Asking, Canvas, Hints, MissionView};
use super::render::{ACCENT, Row, bold, fg, footer_key};
use super::views::{self, Group, View, ViewId};
use super::{Focus, HitBox, Mission, Spot};
use crate::items::{Item, ViewData};
use crate::mux::server::{ClientId, Server};
use crate::repos::Way;
use crate::sidebar::render::Line;
use crate::sidebar::text::{self, width};
use crate::ui::kit::{self, Col, Tone};
use crate::ui::when::{self, Said};

/// What is landing in each repository.
pub const ID: ViewId = ViewId::new("landing");

pub struct LandingView;

impl MissionView for LandingView {
    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        "Landing"
    }

    fn about(&self) -> &'static str {
        "what is landing in each repository, its landing queue or merge queue, and which tabs have them"
    }

    fn detail(&self) -> &'static str {
        "There only while something lands. A landing queue's row moves up, down or out from its menu; merge queues are asked of GitHub and hold everyone's PRs. Settings' \"Landing view\" (view_landing)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "queue", "landing"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Work, 1)
    }

    fn data(&self, s: &mut Server, asking: &Asking<'_>) -> Option<ViewData> {
        let mut d = asking.landing(s)?.clone();
        d.at.get_or_insert(1);
        Some(d)
    }

    fn nav(&self, view: &View) -> (usize, Tone) {
        let items = view.data.items.iter().filter(|i| !views::is_header(i));
        (items.count(), Tone::Dim)
    }

    /// It stays while a client has it in front, so it doesn't vanish under
    /// you once the last landing ends.
    fn stays_while_shown(&self) -> bool {
        true
    }

    fn grouped(&self) -> bool {
        true
    }

    /// Its waiters by their place in the queue.
    fn follows_chosen(&self, _m: &Mission) -> bool {
        true
    }

    fn came_to(&self, s: &mut Server) {
        s.came_to_view(crate::sources::LANDING);
    }

    fn hints(&self, _v: &View, m: &Mission) -> Hints {
        let narrow = (m.laid().0 as usize) < LANDING_OUTPUT_AT;
        let output = m
            .chosen_item()
            .is_some_and(|i| i.data["landing"]["record"]["output"].is_object());
        let rest: &'static [(&'static str, &'static str)] =
            match (narrow && output, m.alone.contains(&ID)) {
                (true, true) => &[("i", "back to the list")],
                (true, false) => &[("i", "its last output")],
                _ => &[],
            };
        Hints {
            rest,
            ..Hints::default()
        }
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        super::render::list(v, c.cols, c.rows, m, 0, c.lines, c.hits);
    }

    /// `i`'s output over the list, whether the board or the list is
    /// drawn; the board of stage cells where it fits.
    #[allow(clippy::too_many_arguments)]
    fn rows_in_list(
        &self,
        view: &View,
        m: &Mission,
        cols: usize,
        rows: usize,
        top_row: usize,
        lines: &mut Vec<Line>,
        hits: &mut Vec<HitBox>,
    ) -> bool {
        if m.alone.contains(&ID)
            && cols < LANDING_OUTPUT_AT
            && let Some(landing) = m
                .chosen_item()
                .and_then(|i| i.data.get("landing"))
                .filter(|l| l.is_object())
        {
            let budget = rows.saturating_sub(1 + lines.len());
            lines.extend(landing_output_over(landing, cols, budget, m));
            return true;
        }
        if stage_board_fits(view, cols, m.snap.now_secs * 1000) {
            stage_rows(view, cols, rows, m, top_row, lines, hits);
            return true;
        }
        false
    }

    fn alone_label(
        &self,
        _m: &Mission,
        cols: usize,
        chosen: Option<&Item>,
    ) -> Option<&'static str> {
        (cols < LANDING_OUTPUT_AT
            && chosen.is_some_and(|i| i.data["landing"]["record"]["output"].is_object()))
        .then_some("Show its last output")
    }

    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        let mut out = Vec::new();
        if item.data.get("prqueue").is_some_and(Value::is_object) {
            // A PR in Switchboard's merge queue.
            let q = &item.data["prqueue"];
            let common = PathBuf::from(text(q, "/common"));
            let number = q.get("number").and_then(Value::as_u64).unwrap_or(0);
            let flag = |k: &str| q.get(k).and_then(Value::as_bool).unwrap_or(false);
            if let Some(t) = ctx
                .tabs
                .iter()
                .find(|t| Some(t.id.to_string().as_str()) == q.get("tab").and_then(Value::as_str))
            {
                out.push(choice(
                    'g',
                    format!("Go to tab {}", t.index),
                    Do::GoTo(t.id),
                ));
            }
            if !flag("testing") {
                let moved = |way| Do::PrMove {
                    common: common.clone(),
                    number,
                    way,
                };
                if !flag("first") {
                    out.push(choice(
                        'n',
                        "Test it once the trains running are done",
                        moved("first"),
                    ));
                    out.push(choice('u', "Move it up in the merge queue", moved("up")));
                }
                if !flag("last") {
                    out.push(choice(
                        'b',
                        "Move it down in the merge queue",
                        moved("down"),
                    ));
                }
            }
            out.push(choice(
                'x',
                "Take it out of the merge queue",
                Do::PrLeave {
                    common: common.clone(),
                    number,
                },
            ));
            let url = text(q, "/url").to_string();
            if !url.is_empty() {
                out.push(choice('o', "Open the PR", Do::Open(url.clone())));
                out.push(choice('y', "Copy its link", Do::Copy(url)));
            }
        } else if item.data.get("landing").is_some_and(Value::is_object) {
            // A worktree landing on its default branch, or waiting to.
            let l = &item.data["landing"];
            let root = PathBuf::from(text(l, "/root"));
            let flag = |k: &str| l.get(k).and_then(Value::as_bool).unwrap_or(false);
            if let Some(t) = ctx
                .tabs
                .iter()
                .find(|t| Some(t.id.to_string().as_str()) == l.get("tab").and_then(Value::as_str))
            {
                out.push(choice(
                    'g',
                    format!("Go to tab {}", t.index),
                    Do::GoTo(t.id),
                ));
            }
            // A waiter moves in the queue, never past the landing one.
            if !flag("holding") {
                let land = |way| Do::Land {
                    root: root.clone(),
                    way,
                };
                if !flag("first") {
                    out.push(choice('n', "Land it next", land("first")));
                    out.push(choice('u', "Move it up in the landing queue", land("up")));
                }
                if !flag("last") {
                    out.push(choice(
                        'b',
                        "Move it down in the landing queue",
                        land("down"),
                    ));
                }
                out.push(choice(
                    'x',
                    "Take it out of the landing queue",
                    Do::LeaveQueue(root.clone()),
                ));
            }
            if l["record"]["output"].is_object() {
                out.push(choice(
                    'o',
                    "Read all of its last output in a pane beside",
                    Do::ReadOutput(PathBuf::from(text(l, "/output"))),
                ));
            }
            out.push(choice(
                'y',
                "Copy its directory",
                Do::Copy(root.to_string_lossy().into_owned()),
            ));
        } else {
            // A PR in GitHub's merge queue, or a merged one kept until it
            // is cleaned up, which has its tab and no URL.
            let q = item
                .data
                .get("queue")
                .filter(|q| q.is_object())
                .unwrap_or(&item.data["landed"]);
            let url = text(q, "/url").to_string();
            if let Some(t) = ctx
                .tabs
                .iter()
                .find(|t| Some(t.id.to_string().as_str()) == q.get("tab").and_then(Value::as_str))
            {
                out.push(choice(
                    'g',
                    format!("Go to tab {}, where it is open", t.index),
                    Do::GoTo(t.id),
                ));
            }
            if crate::worktree::PR_URL.is_match(&url) {
                out.push(choice(
                    'v',
                    "Read the PR here, in a pane beside",
                    Do::ReadHere(url.clone()),
                ));
            }
            if !url.is_empty() {
                out.push(choice(
                    'p',
                    "Open the PR in the browser",
                    Do::Open(url.clone()),
                ));
            }
            let queue = text(q, "/queueUrl");
            if !queue.is_empty() {
                out.push(choice(
                    'q',
                    "Open the merge queue in the browser",
                    Do::Open(queue.to_string()),
                ));
            }
            if !url.is_empty() {
                out.push(choice('y', "Copy its link", Do::Copy(url)));
            }
        }
        out
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }
}

/// UX 2.0's Landing view, as board 193 draws it and board 45 lays it out:
/// each section's columns are the steps of the way its repository lands
/// by (`repos::Way::columns`), every way ending in landed and cleaned up.
/// A cell's widest, its two ends in it: 13 columns of words ("3rd in queue").
const CELL_MAX: usize = 15;
/// From this wide every cell is `CELL_MAX`; narrower, each column is as
/// wide as its widest words.
const CELLS_FULL_AT: usize = 160;
/// The worktree column's width on the board, what it keeps before a
/// waiting cell gives up its words, and the least it narrows to.
const WORKTREE_W: usize = 37;
const WORKTREE_MIN: usize = 20;
/// A waiting cell with no room for its words: the mark alone.
const WAITING_MARK: &str = "◌";
/// Under this wide the chosen worktree's last output is behind `i`.
pub const LANDING_OUTPUT_AT: usize = 140;
/// The detail's labels' column.
const DETAIL_LABEL: usize = 12;

/// How far a stage of a landing has got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    Done,
    Running,
    Waiting,
    Queued,
    Failed,
    /// Waiting on you (Autopilot's view).
    Asks,
}

impl Stage {
    /// Its text's color, its run's background and whether the text is bold.
    pub(crate) fn tone(self) -> Tone {
        match self {
            Stage::Done => Tone::Done,
            Stage::Running => Tone::Working,
            Stage::Waiting => Tone::Dim,
            Stage::Queued => Tone::Landing,
            Stage::Failed => Tone::Failed,
            Stage::Asks => Tone::Needs,
        }
    }

    /// A stage by the name src/autopilot/view.rs gives its look.
    pub(crate) fn named(look: &str) -> Stage {
        match look {
            "done" => Stage::Done,
            "running" => Stage::Running,
            "queued" => Stage::Queued,
            "failed" => Stage::Failed,
            "asks" => Stage::Asks,
            _ => Stage::Waiting,
        }
    }
}

/// A stage's cell: how far it got, its words, and the dim note under it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct StageCell {
    stage: Stage,
    label: String,
    note: String,
}

fn stage_cell(stage: Stage, label: impl Into<String>) -> StageCell {
    StageCell {
        stage,
        label: label.into(),
        note: String::new(),
    }
}

/// A landing's six stages from what the view holds of it (`data.landing`):
/// a worktree is in the landing queue only once its tests, review and leak
/// check are done (queue-and-clean takes the lock after them), so those are
/// done, with the numbers its record (`land-lock record`) holds: the tests
/// passed ("✓ 412", or "✕ 2 of 401" with the failing file under it), the
/// review's clean rounds ("✓ 2 clean", or "round 1" with its reviewer and
/// how long ago under it while it goes on) and the leak check's ("✓ none",
/// "✕ found", or a dim "not run" outside Switchboard's clone, where none
/// runs); without a record, "passed", "clean" and "none". A waiter is
/// queued for the lock at its place; the one holding it is at the step its
/// phase names, a failure included (`tests failed …`, `review blocked …`,
/// the words after it shown in the cell, and `merge conflict <files>`,
/// update-target's merge left for you, in the lock's cell), the check
/// after a clean rebase
/// (`checking …`, `check failed`) in the tests' cell.
fn landing_stages(landing: &serde_json::Value, now_ms: i64) -> [StageCell; 6] {
    let done = |s: &str| stage_cell(Stage::Done, format!("✓ {s}"));
    let running = |s: &str| stage_cell(Stage::Running, s);
    let waiting = || stage_cell(Stage::Waiting, "waiting");
    let record = &landing["record"];
    let number = |v: &serde_json::Value, k: &str| v.get(k).and_then(serde_json::Value::as_u64);
    let words = |v: &serde_json::Value, k: &str| {
        printable(v.get(k).and_then(serde_json::Value::as_str).unwrap_or(""))
    };
    let failed_tests = |t: &serde_json::Value| {
        number(t, "failed").unwrap_or(0) > 0
            || t.get("ok").and_then(serde_json::Value::as_bool) == Some(false)
    };
    let tests = match &record["tests"] {
        t if t.is_object() && failed_tests(t) && number(t, "total").is_none() => StageCell {
            stage: Stage::Failed,
            label: "✕ failed".into(),
            note: words(t, "file"),
        },
        t if t.is_object() && failed_tests(t) => StageCell {
            stage: Stage::Failed,
            label: format!(
                "✕ {} of {}",
                number(t, "failed").unwrap_or(0),
                number(t, "total").unwrap_or(0)
            ),
            note: words(t, "file"),
        },
        t if t.is_object() => match number(t, "passed").or(number(t, "total")) {
            Some(n) => done(&n.to_string()),
            None => done("passed"),
        },
        _ => done("passed"),
    };
    let review = review_cell(&record["review"], now_ms);
    let leak = match number(&record["leak"], "found") {
        Some(n) if n > 0 => stage_cell(Stage::Failed, "✕ found"),
        _ if record["leak"]["skipped"] == true => stage_cell(Stage::Waiting, "not run"),
        _ => done("none"),
    };
    let mut out = [tests, review, leak, waiting(), waiting(), waiting()];
    if landing.get("holding").and_then(serde_json::Value::as_bool) != Some(true) {
        let place = landing
            .get("place")
            .and_then(serde_json::Value::as_u64)
            .unwrap_or(1);
        out[3] = stage_cell(Stage::Queued, ordinal(place));
        return out;
    }
    out[3] = done("held");
    let phase = landing
        .get("phase")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let failed = |rest: &str, or: &str, note: String| {
        let rest = rest.trim_start_matches([':', ' ']).trim();
        StageCell {
            stage: Stage::Failed,
            label: format!("✕ {}", if rest.is_empty() { or } else { rest }),
            note,
        }
    };
    let tests_note = out[0].note.clone();
    if let Some(rest) = phase.strip_prefix("tests failed") {
        out[0] = failed(rest, "failed", tests_note);
    } else if let Some(files) = phase.strip_prefix("merge conflict") {
        // update-target's merge of the default branch, left for you.
        out[3] = failed("", "conflict", printable(files.trim()));
    } else if phase.starts_with("check failed") {
        out[0] = failed("", "check failed", tests_note);
    } else if let Some(rest) = phase.strip_prefix("review blocked") {
        out[1] = failed(rest, "blocked", out[1].note.clone());
    } else if phase.contains("testing") {
        out[0] = running("testing…");
    } else if phase.starts_with("checking") {
        out[0] = running("checking…");
    } else if phase.starts_with("reviewing") {
        // A round under way keeps its number; with none recorded, or the
        // last loop's clean rounds, it says only that it reviews.
        out[1] = if out[1].stage == Stage::Running {
            out[1].clone()
        } else {
            running("reviewing…")
        };
    } else if phase.starts_with("pushing") {
        out[4] = running("pushing…");
    } else if phase.starts_with("applying") {
        out[4] = running("applying…");
    } else if phase.starts_with("cleaning") {
        out[4] = done("pushed");
        out[5] = running("cleaning…");
    }
    out
}

/// A review loop's cell from what its landing recorded (`record.review`):
/// its clean rounds once there are two, else its round, its reviewer and
/// how long ago, waiting on you at its cap; "✓ clean" with no record, since
/// a tab lands only once its review is clean.
fn review_cell(r: &serde_json::Value, now_ms: i64) -> StageCell {
    let number = |k: &str| r.get(k).and_then(serde_json::Value::as_u64);
    if !r.is_object() {
        return stage_cell(Stage::Done, "✓ clean");
    }
    if number("clean_rounds").unwrap_or(0) >= 2 {
        return stage_cell(
            Stage::Done,
            format!("✓ {} clean", number("clean_rounds").unwrap_or(2)),
        );
    }
    let ago = when::ago(
        r.get("at")
            .and_then(serde_json::Value::as_i64)
            .map(|ms| ms / 1000),
        now_ms / 1000,
        Said::Short,
    );
    let at_cap = r["at_cap"].as_bool() == Some(true);
    StageCell {
        stage: if at_cap { Stage::Asks } else { Stage::Running },
        label: round_of_cap(r),
        note: [
            if at_cap {
                "waiting on you".to_string()
            } else {
                printable(r["reviewer"].as_str().unwrap_or(""))
            },
            ago,
        ]
        .into_iter()
        .filter(|w| !w.is_empty())
        .collect::<Vec<_>>()
        .join(" · "),
    }
}

/// A PR in Switchboard's merge queue's cells (`data.prqueue`), as board 193
/// draws them: its review from its landing's record, its checks passed
/// (the queue takes a PR only once they have), its place among those
/// queued or in its train, the train testing, rerunning or next, and
/// landed and cleaned up waiting, since a PR leaves the queue as it merges.
fn prqueue_stages(q: &serde_json::Value, now_ms: i64) -> [StageCell; 6] {
    let waiting = || stage_cell(Stage::Waiting, "waiting");
    let place = q["place"].as_u64().unwrap_or(1);
    let train = q["train"].as_str().map(crate::sources::landing::train_name);
    // A PR in the train ahead is next, though the queue counts it as
    // testing too.
    let next = q["next"].as_bool() == Some(true);
    let testing = !next && q["testing"].as_bool() == Some(true);
    let (queued, train_cell) = if testing {
        let ago = when::ago(
            q["since"].as_i64().map(|ms| ms / 1000),
            now_ms / 1000,
            Said::Short,
        );
        let label = if q["rerun"].as_bool() == Some(true) {
            "rerunning"
        } else {
            "testing"
        };
        (
            stage_cell(Stage::Done, format!("✓ {}", ordinal(place))),
            StageCell {
                stage: Stage::Running,
                label: label.into(),
                note: if ago.is_empty() {
                    String::new()
                } else {
                    format!("CI · {ago}")
                },
            },
        )
    } else if next {
        (
            stage_cell(Stage::Done, "✓ next"),
            StageCell {
                stage: Stage::Queued,
                label: "next".into(),
                note: train.unwrap_or_default(),
            },
        )
    } else {
        (stage_cell(Stage::Queued, ordinal(place)), waiting())
    };
    // Its train's CI looked passed once: the queue merges it on the next
    // look that agrees (a job that waits on another shows only once that
    // one ends), or failed to merge it and tries again.
    let (train_cell, landed) = match (
        testing && q["passed"].as_bool() == Some(true),
        q["mergeFailures"].as_u64().unwrap_or(0),
    ) {
        (true, 0) => (stage_cell(Stage::Running, "confirming"), waiting()),
        (true, n) => (
            stage_cell(Stage::Done, "✓ passed"),
            StageCell {
                stage: Stage::Failed,
                label: "✕ not merged".into(),
                note: format!("{n} tries"),
            },
        ),
        _ => (train_cell, waiting()),
    };
    [
        review_cell(&q["record"]["review"], now_ms),
        stage_cell(Stage::Done, "✓ passed"),
        queued,
        train_cell,
        landed,
        waiting(),
    ]
}

/// A merged PR's cells while its worktree is still there (`data.landed`):
/// every step done, landed merged, and cleaned up under way while
/// queue-and-clean cleans it up, else waiting on its worktree.
fn landed_stages(landed: &serde_json::Value) -> Vec<StageCell> {
    let way = landed["way"]
        .as_str()
        .and_then(Way::parse)
        .unwrap_or(Way::GithubQueue);
    let columns = way.columns();
    let mut out: Vec<StageCell> = columns[..columns.len() - 2]
        .iter()
        .map(|_| stage_cell(Stage::Done, "✓"))
        .collect();
    out.push(stage_cell(Stage::Done, "✓ merged"));
    out.push(if landed["cleaning"].as_bool() == Some(true) {
        stage_cell(Stage::Running, "cleaning…")
    } else {
        stage_cell(Stage::Waiting, "worktree left")
    });
    out
}

/// A GitHub merge queue row's stages from what the view holds of it
/// (`data.queue.state` and `position`), as board 193 draws them: GitHub
/// lets a PR into the queue only once its checks pass and it is approved,
/// so those are done, its review unknown to the workspace (a dash); the
/// queued cell is its place, its checks running, or a failure when it
/// can't merge; merging is the landed stage running. Cleaned up waits,
/// since the row leaves the queue once it merges.
fn queue_stages(queue: &serde_json::Value) -> [StageCell; 6] {
    let state = queue
        .get("state")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("");
    let position = queue
        .get("position")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);
    let waiting = || stage_cell(Stage::Waiting, "waiting");
    let mut out = [
        stage_cell(Stage::Waiting, "—"),
        stage_cell(Stage::Done, "✓ passed"),
        stage_cell(Stage::Done, "✓ approved"),
        stage_cell(Stage::Queued, ordinal(position.max(1))),
        waiting(),
        waiting(),
    ];
    match state {
        "AWAITING_CHECKS" => out[3] = stage_cell(Stage::Running, "checks…"),
        "UNMERGEABLE" => out[3] = stage_cell(Stage::Failed, "✕ can't merge"),
        "MERGEABLE" => out[3] = stage_cell(Stage::Done, "✓ ready"),
        "LOCKED" => {
            out[3] = stage_cell(Stage::Done, "✓ ready");
            out[4] = stage_cell(Stage::Running, "merging…");
        }
        _ => {}
    }
    out
}

/// `n` with its English ordinal suffix: 1st, 2nd, 11th.
pub(crate) fn ordinal(n: u64) -> String {
    let suffix = match (n % 10, n % 100) {
        (1, m) if m != 11 => "st",
        (2, m) if m != 12 => "nd",
        (3, m) if m != 13 => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// An item's stage cells, none for a row that isn't a landing, a PR in a
/// merge queue or a merged PR kept until it is cleaned up.
fn stages_of(item: &Item, now_ms: i64) -> Vec<StageCell> {
    let of = |k: &str| item.data.get(k).filter(|v| v.is_object());
    if let Some(landing) = of("landing") {
        landing_stages(landing, now_ms).to_vec()
    } else if let Some(queue) = of("queue") {
        queue_stages(queue).to_vec()
    } else if let Some(q) = of("prqueue") {
        prqueue_stages(q, now_ms).to_vec()
    } else if let Some(landed) = of("landed") {
        landed_stages(landed)
    } else {
        Vec::new()
    }
}

/// The way a section's heading names (`data.way`).
fn way_of(item: &Item) -> Option<Way> {
    item.data
        .get("way")
        .and_then(serde_json::Value::as_str)
        .and_then(Way::parse)
}

/// The stage names a section's heading puts over its cells: its way's.
fn heads_of(item: &Item) -> &'static [&'static str] {
    way_of(item).map_or(&[], Way::columns)
}

/// A section of the Landing view laid out across `cols`: the worktree
/// column and each cell's, from x 0 of the line, and whether a waiting
/// cell shows its mark alone.
#[derive(Clone, Debug, PartialEq, Eq)]
struct StageLayout {
    worktree: (usize, usize),
    cells: Vec<(usize, usize)>,
    marks: bool,
}

/// How a section whose cells are `rows` lays out across `cols`, as board
/// 45 says: the cells at the right edge one column apart, each `CELL_MAX`
/// from 160 columns, the worktree column stretching over what is left.
/// Narrower, the cells narrow to their widest words; then, when the
/// worktree column would be under its width on the board, a waiting cell
/// shows ◌ alone, so a column where every row waits is three wide; then
/// the worktree column narrows to 20. `None` when even that doesn't fit.
fn stage_layout(cols: usize, heads: &[&str], rows: &[Vec<StageCell>]) -> Option<StageLayout> {
    // A row starts with the pointer and a space, and leaves the last
    // column empty.
    let room = cols.saturating_sub(3);
    let widest = |c: usize, marks: bool| {
        let words = rows
            .iter()
            .filter_map(|r| r.get(c))
            .map(|cell| {
                let label = if marks && cell.stage == Stage::Waiting {
                    WAITING_MARK
                } else {
                    cell.label.as_str()
                };
                width(label).max(width(&cell.note).saturating_sub(2))
            })
            .max()
            .unwrap_or(1);
        let all_wait = rows
            .iter()
            .all(|r| r.get(c).is_none_or(|cell| cell.stage == Stage::Waiting));
        let head = if marks && all_wait {
            0
        } else {
            heads.get(c).map_or(0, |h| width(h))
        };
        (words.max(head) + 2).min(CELL_MAX)
    };
    let widths = |full: bool, marks: bool| -> Vec<usize> {
        (0..heads.len())
            .map(|c| if full { CELL_MAX } else { widest(c, marks) })
            .collect()
    };
    let cells_w = |w: &[usize]| w.iter().sum::<usize>() + w.len();
    let tries = [
        (cols >= CELLS_FULL_AT, false, WORKTREE_W),
        (false, false, WORKTREE_W),
        (false, true, WORKTREE_MIN),
    ];
    let (widths, marks) = tries
        .into_iter()
        .map(|(full, marks, least)| (widths(full, marks), marks, least))
        .find(|(w, _, least)| room >= cells_w(w) + least)
        .map(|(w, marks, _)| (w, marks))?;
    let mut wanted = vec![Col::Stretch {
        weight: 1,
        min: WORKTREE_MIN,
        max: None,
    }];
    wanted.extend(widths.iter().map(|&w| Col::Right { natural: w, cap: w }));
    let at = kit::columns(&wanted, room, 1, &[]);
    let place = |c: Option<(usize, usize)>| c.map_or((2, 0), |(x, w)| (x + 2, w));
    Some(StageLayout {
        worktree: place(at[0]),
        cells: at[1..].iter().map(|&c| place(c)).collect(),
        marks,
    })
}

/// Whether every section of the Landing view lays out across `cols`.
fn stage_board_fits(view: &View, cols: usize, now_ms: i64) -> bool {
    stage_sections(view, now_ms)
        .iter()
        .all(|(heads, rows)| heads.is_empty() || stage_layout(cols, heads, rows).is_some())
}

/// Each section's stage names and its rows' cells, a section to each
/// heading (and one before the first, with no names).
fn stage_sections(view: &View, now_ms: i64) -> Vec<(&'static [&'static str], Vec<Vec<StageCell>>)> {
    let mut out: Vec<(&'static [&'static str], Vec<Vec<StageCell>>)> = vec![(&[], Vec::new())];
    for item in &view.data.items {
        if views::is_header(item) {
            out.push((heads_of(item), Vec::new()));
            continue;
        }
        let cells = stages_of(item, now_ms);
        if let Some(last) = out.last_mut()
            && !cells.is_empty()
        {
            last.1.push(cells);
        }
    }
    out
}

/// What the chosen worktree waits on, from what the view holds of it.
fn waits_on(landing: &serde_json::Value, now_ms: i64) -> String {
    if landing.get("holding").and_then(serde_json::Value::as_bool) == Some(true) {
        return "nothing: it holds the lock".into();
    }
    let holder = &landing["holder"];
    let name = holder["name"].as_str().unwrap_or("");
    if name.is_empty() {
        return "its turn for the lock".into();
    }
    let phase = holder["phase"].as_str().unwrap_or("landing");
    let since = when::ago(
        holder["since"].as_i64().map(|ms| ms / 1000),
        now_ms / 1000,
        Said::Short,
    );
    let mut out = format!("{name}, which holds the lock · {phase}");
    if !since.is_empty() {
        out.push_str(&format!(" · {since}"));
    }
    out
}

/// What happens next for the chosen worktree.
fn then_words(landing: &serde_json::Value) -> String {
    let onto = landing["target"]
        .as_str()
        .map_or("the default branch".to_string(), |t| t.to_string());
    if landing.get("holding").and_then(serde_json::Value::as_bool) != Some(true) {
        return format!("takes the lock at its turn, catches up with {onto}, pushes, cleans up");
    }
    let phase = landing["phase"].as_str().unwrap_or("");
    if phase.starts_with("merge conflict") {
        "waits for you to resolve the merge in its worktree and run update-target again".into()
    } else if phase.starts_with("tests failed")
        || phase.starts_with("check failed")
        || phase.starts_with("review blocked")
    {
        "lets go of the lock, fixes it, and lands again".into()
    } else if phase.contains("testing") || phase.starts_with("checking") {
        format!("pushes onto {onto}, then cleans up")
    } else if phase.starts_with("reviewing") {
        format!("pushes onto {onto} once the review is clean")
    } else if phase.starts_with("pushing") {
        "applies what landed, then cleans up".into()
    } else if phase.starts_with("applying") {
        "cleans up".into()
    } else if phase.starts_with("cleaning") {
        "lets go of the lock".into()
    } else {
        format!("catches up with {onto}, pushes, cleans up")
    }
}

/// A review round with its cap, `round 21 of 20`, as codex-review recorded
/// it (`round 3` from a build that recorded no cap).
fn round_of_cap(review: &serde_json::Value) -> String {
    let round = review["round"].as_u64().unwrap_or(1);
    match review["cap"].as_u64() {
        Some(cap) => format!("round {round} of {cap}"),
        None => format!("round {round}"),
    }
}

/// The chosen worktree's last review round, in a line: its round, its
/// reviewer, how long ago, and codex-review's summary.
fn review_line(review: &serde_json::Value, now_ms: i64) -> String {
    let mut parts = vec![round_of_cap(review)];
    if review["at_cap"].as_bool() == Some(true) {
        parts.push("waiting on you".to_string());
    }
    if let Some(r) = review["reviewer"].as_str().filter(|r| !r.is_empty()) {
        parts.push(r.to_string());
    }
    let ago = when::ago(
        review["at"].as_i64().map(|ms| ms / 1000),
        now_ms / 1000,
        Said::Ago,
    );
    if !ago.is_empty() {
        parts.push(ago);
    }
    if let Some(n) = review["clean_rounds"].as_u64().filter(|n| *n > 0) {
        parts.push(format!("{n} clean"));
    } else if let Some(n) = review["findings"].as_u64() {
        parts.push(format!("{n} found"));
    }
    if let Some(s) = review["summary"].as_str().filter(|s| !s.is_empty()) {
        parts.push(s.to_string());
    }
    printable(&parts.join(" · "))
}

/// The keys the chosen worktree's detail offers: Enter its menu, and on a
/// narrow screen `i` its last output over the list (`serve::landing_key`).
fn landing_keys(landing: &serde_json::Value, narrow: bool) -> Vec<(&'static str, &'static str)> {
    let mut keys = vec![(
        "Enter",
        "go to its tab, move it in the queue, read its output",
    )];
    if narrow && landing["record"]["output"].is_object() {
        keys.push(("i", "its last output here"));
    }
    keys
}

/// The chosen worktree's detail under the rows, as board 5 draws it: what
/// it waits on, what happens then and where it is, its keys, then its last
/// review round (or its last tests) with the tail of that output, faint,
/// and what earlier rounds found with the commit that fixed each. `output`
/// is how many of the output's lines it shows; under `LANDING_OUTPUT_AT` columns
/// it shows none, `i` showing them over the list.
fn landing_detail(
    landing: &serde_json::Value,
    cols: usize,
    output: usize,
    m: &Mission,
    top_row: usize,
    hits: &mut Vec<HitBox>,
) -> Vec<Line> {
    let theme = &m.snap.theme;
    let now_ms = m.snap.now_secs * 1000;
    let narrow = cols < LANDING_OUTPUT_AT;
    let mut lines = vec![Line {
        spans: vec![kit::rule(cols, theme)],
        fill: None,
    }];
    let value_w = cols.saturating_sub(DETAIL_LABEL + 2).min(kit::WRAP_MAX);
    let fact = |label: &str, value: &str| {
        let mut row = Row::default();
        row.put(
            format!("  {label:<w$}", w = DETAIL_LABEL - 2),
            fg(theme.dim),
        )
        .put(text::cut(&printable(value), value_w), fg(theme.text));
        row.line(cols, None)
    };
    lines.push(fact("waits on", &waits_on(landing, now_ms)));
    lines.push(fact("then", &then_words(landing)));
    lines.push(fact(
        "worktree",
        &crate::paths::tilde(landing["root"].as_str().unwrap_or_default()),
    ));
    let keys = landing_keys(landing, narrow);
    if !keys.is_empty() {
        let y = (top_row + lines.len()) as u16;
        let mut spans = vec![Span::raw(" ".repeat(DETAIL_LABEL))];
        for (key, what) in keys {
            let x0 = text::spans_width(&spans);
            let parsed = footer_key(key);
            let pointed = parsed
                .is_some_and(|k| m.hover == Some(Spot::Key(k)) || m.focus == Some(Focus::Key(k)));
            let lit = pointed || (key == "i" && m.alone.contains(&ID));
            spans.extend(kit::keycap(key, what, lit, m.snap.caps, theme));
            if let Some(k) = parsed {
                hits.push(HitBox {
                    y,
                    x0: x0 as u16,
                    x1: text::spans_width(&spans).saturating_sub(1) as u16,
                    spot: Spot::Key(k),
                });
            }
        }
        lines.push(Line {
            spans: text::fit_spans(spans, cols, Style::new()),
            fill: None,
        });
    }
    let record = &landing["record"];
    let review = &record["review"];
    let out = &record["output"];
    // The section named for what the kept output came from: the tests run
    // again after the review are the last tests, not the last review.
    let tests_last = out["of"].as_str() == Some("tests") && record["tests"].is_object();
    let last = if review.is_object() && !tests_last {
        Some(("Last review", review_line(review, now_ms)))
    } else if record["tests"].is_object() {
        let t = &record["tests"];
        let failed = t["failed"].as_u64().unwrap_or(0);
        let file = t["file"]
            .as_str()
            .filter(|f| !f.is_empty())
            .map(|f| format!(" · {}", printable(f)))
            .unwrap_or_default();
        let words = if failed > 0 {
            format!(
                "{failed} of {} failed{file}",
                t["total"].as_u64().unwrap_or(0)
            )
        } else if t["ok"].as_bool() == Some(false) {
            format!("failed{file}")
        } else {
            match t["passed"].as_u64().or(t["total"].as_u64()) {
                Some(n) => format!("{n} passed"),
                None => "passed".into(),
            }
        };
        Some(("Last tests", words))
    } else {
        None
    };
    if let Some((label, words)) = last {
        lines.push(Line {
            spans: kit::label(label, Tone::Dim, None, cols, theme),
            fill: None,
        });
        let mut row = Row::default();
        row.put(
            format!("  {}", text::cut(&words, cols.saturating_sub(3))),
            fg(theme.text),
        );
        lines.push(row.line(cols, None));
    }
    for found in record["found"].as_array().into_iter().flatten() {
        let mut row = Row::default();
        row.put(
            format!("  round {} found ", found["round"].as_u64().unwrap_or(0)),
            fg(theme.dim),
        )
        .put(
            printable(found["title"].as_str().unwrap_or_default()),
            fg(theme.text),
        );
        match found["fixed_by"].as_str().filter(|c| !c.is_empty()) {
            Some(commit) => row
                .put(" · fixed by ", fg(theme.dim))
                .put(printable(commit), fg(ACCENT)),
            None => row.put(" · not fixed", fg(theme.dim)),
        };
        lines.push(row.line(cols, None));
    }
    if !narrow {
        let tail: Vec<&str> = out["tail"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
            .collect();
        for line in &tail[tail.len().saturating_sub(output)..] {
            let mut row = Row::default();
            row.put(
                format!("  {}", printable(line)),
                Style::new().fg(theme.dim).add_modifier(Modifier::DIM),
            );
            lines.push(row.line(cols, None));
        }
    }
    lines
}

/// A line of a recorded output as text alone: a tab a space and every
/// other control character dropped, so an escape sequence in a log (a
/// clipboard write, a graphics command) is shown inert, never sent to the
/// terminal.
fn printable(line: &str) -> String {
    line.chars()
        .filter_map(|c| match c {
            '\t' => Some(' '),
            c if c.is_control() => None,
            c => Some(c),
        })
        .collect()
}

/// The chosen worktree's last output over the list (`i`, on a screen too
/// narrow to show it under the rows), as many of its last lines as fit.
fn landing_output_over(
    landing: &serde_json::Value,
    cols: usize,
    rows: usize,
    m: &Mission,
) -> Vec<Line> {
    let theme = &m.snap.theme;
    let out = &landing["record"]["output"];
    let of = if out["of"].as_str() == Some("review") {
        "Last review"
    } else {
        "Last tests"
    };
    let mut lines = vec![Line {
        spans: kit::label(of, Tone::Dim, None, cols, theme),
        fill: None,
    }];
    let tail: Vec<&str> = out["tail"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str)
        .collect();
    let room = rows.saturating_sub(lines.len());
    for line in &tail[tail.len().saturating_sub(room)..] {
        let mut row = Row::default();
        row.put(format!("  {}", printable(line)), fg(theme.text));
        lines.push(row.line(cols, None));
    }
    lines
}

/// UX 2.0's Landing view: each repository's queue under its heading (how
/// it lands, its counts at the right edge) and the stages' names, each
/// worktree two lines, its name bold with a cell per stage, then a dim
/// note of where it is with each cell's note under it; then the chosen
/// worktree's detail.
fn stage_rows(
    view: &View,
    cols: usize,
    rows: usize,
    m: &Mission,
    top_row: usize,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
) {
    let theme = &m.snap.theme;
    let now_ms = m.snap.now_secs * 1000;
    let items = &view.data.items;
    let budget = rows.saturating_sub(1 + lines.len());
    let cursor = (m.cursor.max(0) as usize).min(items.len().saturating_sub(1));
    let chosen_landing = items
        .get(cursor)
        .filter(|_| m.cursor >= 0)
        .and_then(|i| i.data.get("landing"))
        .filter(|l| l.is_object());
    // The rows each item takes: a heading its line, then its stage names
    // and the dashed rule under them; a landing or a queued PR its row of
    // cells and its note; anything else a line.
    let height = |item: &Item| {
        if views::is_header(item) {
            if heads_of(item).is_empty() { 1 } else { 3 }
        } else if stages_of(item, now_ms).is_empty() {
            1
        } else {
            2
        }
    };
    let all: usize = items.iter().map(height).sum();
    // The detail without its output's lines, kept at least half the room
    // from the rows; what the rows and the whole detail leave goes to
    // those, so its newest lines are the ones shown.
    let mut scratch = Vec::new();
    let detail = chosen_landing
        .map(|l| landing_detail(l, cols, 0, m, 0, &mut scratch).len())
        .unwrap_or(0);
    let row_budget = budget.saturating_sub(detail.min(budget / 2));
    let output_lines = budget.saturating_sub(detail + all.min(row_budget));
    // As many as fit, from as far back of the chosen one as they can, so
    // it is always in sight.
    let mut first = cursor;
    let mut used = items.get(cursor).map_or(0, height);
    while first > 0 && used + height(&items[first - 1]) <= row_budget {
        first -= 1;
        used += height(&items[first]);
    }
    let mut shown = 0;
    let room = items[first.min(items.len())..]
        .iter()
        .take_while(|i| {
            shown += height(i);
            shown <= row_budget
        })
        .count()
        .max(1);
    // Each section's layout, by the heading it is under.
    let layouts: Vec<Option<StageLayout>> = stage_sections(view, now_ms)
        .iter()
        .map(|(heads, rows)| stage_layout(cols, heads, rows))
        .collect();
    let mut section = items[..first.min(items.len())]
        .iter()
        .filter(|i| views::is_header(i))
        .count();
    for (index, item) in items.iter().enumerate().skip(first).take(room) {
        let chosen = index == cursor && m.cursor >= 0;
        let fill = if chosen {
            Some(theme.highlight)
        } else if m.hover == Some(Spot::Index(index as isize)) {
            Some(theme.panel)
        } else {
            None
        };
        let mut hit = |lines: &Vec<Line>| {
            hits.push(HitBox {
                y: (top_row + lines.len()) as u16,
                x0: 0,
                x1: cols.saturating_sub(1) as u16,
                spot: Spot::Index(index as isize),
            });
        };
        if views::is_header(item) {
            section += 1;
        }
        let layout = layouts.get(section).cloned().flatten();
        if views::is_header(item) {
            hit(lines);
            let right = item
                .data
                .get("right")
                .and_then(serde_json::Value::as_str)
                .map(str::to_string)
                .unwrap_or_else(|| {
                    item.data
                        .get("count")
                        .and_then(serde_json::Value::as_u64)
                        .unwrap_or(0)
                        .to_string()
                });
            let room = cols.saturating_sub(1);
            let at = kit::columns(
                &[
                    Col::Stretch {
                        weight: 1,
                        min: 1,
                        max: None,
                    },
                    Col::Right {
                        natural: width(&right),
                        cap: room / 2,
                    },
                ],
                room,
                2,
                &[1],
            );
            let mut heading = Vec::new();
            if let Some(col) = at[0] {
                // The repository's name, then the way it lands by and when
                // a tab there is done, dim (board 193).
                // The repository's name alone where its words follow it.
                let shown = item
                    .data
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .filter(|_| item.data.get("words").is_some())
                    .unwrap_or(&item.title);
                let mut name = vec![Span::styled(format!(" {shown}"), bold(theme.bright))];
                if let Some(words) = item
                    .data
                    .get("words")
                    .and_then(serde_json::Value::as_str)
                    .filter(|w| !w.is_empty())
                {
                    name.push(Span::styled(format!("   {words}"), fg(theme.dim)));
                }
                kit::place(&mut heading, name, col);
            }
            if let Some(col) = at[1] {
                kit::place(&mut heading, vec![Span::styled(right, fg(theme.dim))], col);
            }
            lines.push(Line {
                spans: text::fit_spans(heading, cols, Style::new()),
                fill,
            });
            let names = heads_of(item);
            if let Some(layout) = layout.filter(|_| !names.is_empty()) {
                let first = if way_of(item) == Some(Way::Direct) {
                    "worktree"
                } else {
                    "pull request"
                };
                let mut heads = Vec::new();
                kit::place(
                    &mut heads,
                    vec![Span::styled(first, fg(theme.dim))],
                    layout.worktree,
                );
                for (name, &col) in names.iter().zip(&layout.cells) {
                    kit::place(
                        &mut heads,
                        vec![Span::styled(kit::centered(name, col.1), fg(theme.dim))],
                        col,
                    );
                }
                lines.push(Line {
                    spans: text::fit_spans(heads, cols, Style::new()),
                    fill: None,
                });
                lines.push(Line {
                    spans: vec![kit::head_rule(cols, theme)],
                    fill: None,
                });
            }
            continue;
        }
        let pointer = if chosen { "▌" } else { " " };
        let stages = stages_of(item, now_ms);
        let Some(layout) = layout.filter(|_| !stages.is_empty()) else {
            hit(lines);
            let mut row = Row::default();
            row.put(pointer, fg(ACCENT))
                .put(" ", Style::new())
                .put(item.title.clone(), fg(theme.text))
                .put("  ", Style::new())
                .put(item.detail.clone(), fg(theme.dim));
            lines.push(row.line(cols, fill));
            continue;
        };
        let name = item
            .title
            .split_once(". ")
            .map_or(item.title.as_str(), |(_, n)| n);
        hit(lines);
        let mut top = vec![Span::styled(pointer, fg(ACCENT)), Span::raw(" ")];
        kit::place(
            &mut top,
            vec![Span::styled(name.to_string(), bold(theme.bright))],
            layout.worktree,
        );
        let mut under = vec![Span::styled(pointer, fg(ACCENT)), Span::raw(" ")];
        kit::place(
            &mut under,
            vec![Span::styled(item.detail.clone(), fg(theme.dim))],
            layout.worktree,
        );
        for (cell, &col) in stages.iter().zip(&layout.cells) {
            let label = if layout.marks && cell.stage == Stage::Waiting {
                WAITING_MARK
            } else {
                cell.label.as_str()
            };
            kit::place(
                &mut top,
                kit::cell(label, col.1, cell.stage.tone(), m.snap.caps, theme),
                col,
            );
            if !cell.note.is_empty() {
                kit::place(
                    &mut under,
                    vec![kit::cell_note(&cell.note, col.1, theme)],
                    col,
                );
            }
        }
        lines.push(Line {
            spans: text::fit_spans(top, cols, Style::new()),
            fill,
        });
        hit(lines);
        lines.push(Line {
            spans: text::fit_spans(under, cols, Style::new()),
            fill,
        });
    }
    if let Some(landing) = chosen_landing {
        let detail = landing_detail(landing, cols, output_lines, m, top_row + lines.len(), hits);
        let room = rows.saturating_sub(1 + lines.len());
        lines.extend(detail.into_iter().take(room));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::render::screen;
    use crate::mission::render::tests::{list_view, mission, texts};
    use crate::ui::Theme;
    use ratatui::style::Color;

    /// A Landing view's section heading for a repository landing `way`.
    fn landing_header(way: &str, id: &str, title: &str, count: usize) -> Item {
        let mut h = views::header(id, title, count);
        h.data["way"] = serde_json::json!(way);
        h
    }

    #[test]
    fn the_check_after_a_clean_rebase_shows_in_the_tests_cell() {
        let at = |phase: &str| {
            landing_stages(&serde_json::json!({ "holding": true, "phase": phase }), 0)[0]
                .label
                .clone()
        };
        assert_eq!(at("checking after the rebase"), "checking…");
        assert_eq!(at("check failed"), "✕ check failed");
        assert_eq!(at("rebasing and testing again"), "testing…");
    }

    #[test]
    fn a_landing_outside_switchboard_s_clone_has_its_leak_check_not_run() {
        let landing = serde_json::json!({
            "holding": true,
            "phase": "pushing",
            "record": { "leak": { "skipped": true } },
        });
        let cells = landing_stages(&landing, 0);
        assert_eq!(cells[2], stage_cell(Stage::Waiting, "not run"));
        let found = serde_json::json!({ "holding": true, "record": { "leak": { "found": 0 } } });
        assert_eq!(landing_stages(&found, 0)[2].label, "✓ none");
    }

    #[test]
    fn a_merge_left_with_conflicts_is_a_red_lock_cell_naming_its_files() {
        let landing =
            serde_json::json!({ "holding": true, "phase": "merge conflict src/a.rs b.md" });
        let cells = landing_stages(&landing, 0);
        assert_eq!(cells[3].stage, Stage::Failed);
        assert_eq!(cells[3].label, "✕ conflict");
        assert_eq!(cells[3].note, "src/a.rs b.md");
        assert!(then_words(&landing).contains("resolve the merge"));
    }

    #[test]
    fn the_chosen_landing_stays_in_sight_under_two_headings() {
        let landing = |n: usize| {
            Item::new(format!("land:/w/{n}"), format!("1. landing-{n}"))
                .detail("waiting")
                .data(serde_json::json!({ "landing": { "holding": false, "place": n } }))
        };
        let mut items = vec![landing_header(
            "direct",
            "/a:direct",
            "app · straight to main",
            4,
        )];
        items.extend((1..=4).map(landing));
        items.push(landing_header(
            "direct",
            "/b:direct",
            "api · straight to main",
            5,
        ));
        items.extend((5..=9).map(landing));
        let last = items.len() - 1;
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::landing_view::ID,
                "Landing",
                items,
            )],
        );
        m.view = 1;
        m.cursor = last as isize;
        let (lines, _) = screen(&m, 140, 24);
        let text = texts(&lines);
        assert!(
            text[..23].iter().any(|l| l.contains("landing-9")),
            "{text:#?}"
        );
    }

    #[test]
    fn landing_fills_the_screen_whatever_the_headings_out_of_sight() {
        let landing = |n: usize| {
            Item::new(format!("land:/w/{n}"), format!("1. landing-{n}"))
                .detail("waiting")
                .data(serde_json::json!({ "landing": { "holding": false, "place": 1 } }))
        };
        let mut items = Vec::new();
        for n in 1..=12 {
            items.push(landing_header(
                "direct",
                &format!("/r{n}:direct"),
                &format!("repo-{n}"),
                1,
            ));
            items.push(landing(n));
        }
        let last = items.len() - 1;
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::landing_view::ID,
                "Landing",
                items,
            )],
        );
        m.view = 1;
        m.cursor = last as isize;
        let (lines, _) = screen(&m, 140, 26);
        let text = texts(&lines);
        let shown = text.iter().filter(|l| l.contains("landing-")).count();
        // 22 rows under the bar: the chosen one's detail, then three
        // repositories of five and the landing before them.
        assert_eq!(shown, 4, "{text:#?}");
        assert!(text[..25].iter().any(|l| l.contains("landing-12")));
    }

    #[test]
    fn a_recorded_output_s_escape_sequences_are_shown_inert() {
        assert_eq!(
            printable("ok\u{1b}]52;c;aGk=\u{7}\tdone\u{9b}2J"),
            "ok]52;c;aGk= done2J"
        );
    }

    #[test]
    fn a_landing_s_record_puts_its_numbers_in_its_cells() {
        let now = 1_000_000_000;
        let cells = |record: serde_json::Value| {
            landing_stages(
                &serde_json::json!({ "holding": false, "place": 1, "record": record }),
                now,
            )
        };
        let none = cells(serde_json::Value::Null);
        assert_eq!(
            [&none[0].label, &none[1].label, &none[2].label],
            ["✓ passed", "✓ clean", "✓ none"],
            "without a record, the words of before"
        );
        let passed = cells(serde_json::json!({
            "tests": { "passed": 412, "failed": 0, "total": 412 },
            "review": { "round": 3, "reviewer": "codex", "clean_rounds": 2 },
            "leak": { "found": 0 },
        }));
        assert_eq!(
            [&passed[0].label, &passed[1].label, &passed[2].label],
            ["✓ 412", "✓ 2 clean", "✓ none"]
        );
        let failing = cells(serde_json::json!({
            "tests": { "passed": 399, "failed": 2, "total": 401, "file": "tests/it/mission.rs" },
            "review": { "round": 1, "reviewer": "codex", "at": now - 180_000 },
            "leak": { "found": 1 },
        }));
        assert_eq!(
            (
                failing[0].stage,
                failing[0].label.as_str(),
                failing[0].note.as_str()
            ),
            (Stage::Failed, "✕ 2 of 401", "tests/it/mission.rs")
        );
        assert_eq!(
            (
                failing[1].stage,
                failing[1].label.as_str(),
                failing[1].note.as_str()
            ),
            (Stage::Running, "round 1", "codex · 3m")
        );
        assert_eq!(
            (failing[2].stage, failing[2].label.as_str()),
            (Stage::Failed, "✕ found")
        );
        let again = landing_stages(
            &serde_json::json!({ "holding": true, "phase": "reviewing again", "record": {
                "review": { "round": 2, "reviewer": "codex", "clean_rounds": 0, "at": now },
            } }),
            now,
        );
        assert_eq!(
            (
                again[1].stage,
                again[1].label.as_str(),
                again[1].note.as_str()
            ),
            (Stage::Running, "round 2", "codex · <1m"),
            "a review under way keeps its round"
        );
        let unrecorded = landing_stages(
            &serde_json::json!({ "holding": true, "phase": "reviewing" }),
            now,
        );
        assert_eq!(unrecorded[1].label, "reviewing…");
        let uncounted = cells(serde_json::json!({
            "tests": { "ok": false, "file": "Tests (macOS arm64)" },
        }));
        assert_eq!(
            (
                uncounted[0].stage,
                uncounted[0].label.as_str(),
                uncounted[0].note.as_str()
            ),
            (Stage::Failed, "✕ failed", "Tests (macOS arm64)"),
            "a CI failure the log gave no counts for"
        );
    }

    /// A Landing view of one repository: a holder testing with a record,
    /// two waiters, and the holder chosen.
    fn landing_board() -> Mission {
        let tail: Vec<String> = (1..=30).map(|n| format!("test line {n} ... ok")).collect();
        let holder = Item::new("land:/w/a", "1. note-stable-ids")
            .detail("landing · pushing · tab 3")
            .data(serde_json::json!({ "landing": {
                "root": "/w/note-stable-ids", "tab": "@3", "holding": true, "phase": "pushing",
                "output": "/w/.git/landing-output.log",
                "record": {
                    "tests": { "passed": 412, "failed": 0, "total": 412 },
                    "review": { "round": 2, "reviewer": "codex", "clean_rounds": 2,
                                "summary": "No issues left." },
                    "found": [{ "round": 1, "title": "The lock leaks on Esc", "fixed_by": "abc1234" }],
                    "output": { "of": "review", "tail": tail },
                },
            } }));
        let waiter = |n: &str, place: u64, first: bool, last: bool| {
            Item::new(format!("land:/w/{n}"), format!("{}. {n}", place + 1))
                .detail("waiting · tab 4")
                .data(serde_json::json!({ "landing": {
                    "root": format!("/w/{n}"), "holding": false, "place": place,
                    "first": first, "last": last,
                    "holder": { "name": "note-stable-ids", "phase": "pushing" },
                } }))
        };
        let mut heading =
            landing_header("direct", "/r:direct", "switchboard · straight on main", 3);
        heading.data["right"] = "3 landing · 1 holds the lock".into();
        let items = vec![
            heading,
            holder,
            waiter("note-benchmark", 1, true, false),
            waiter("note-tips", 2, false, true),
        ];
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::landing_view::ID,
                "Landing",
                items,
            )],
        );
        m.view = 1;
        m.cursor = 1;
        m
    }

    #[test]
    fn landing_s_columns_fill_any_width_and_narrow_in_board_45_s_order() {
        let m = landing_board();
        // The last tinted column of a row: the cells end at the right edge.
        let tinted_end = |line: &Line| {
            line.spans
                .iter()
                .fold((0, 0), |(x, end), s| {
                    let next = x + width(&s.content);
                    (
                        next,
                        if s.style.bg.is_some() && s.style.bg != Some(Theme::DARK.highlight) {
                            next
                        } else {
                            end
                        },
                    )
                })
                .1
        };
        let row_of =
            |text: &[String], what: &str| text.iter().position(|l| l.contains(what)).unwrap();
        for cols in [120, 160, 240] {
            let (lines, _) = screen(&m, cols, 40);
            let text = texts(&lines);
            let heading = &text[row_of(&text, "straight on main")];
            assert!(
                heading.trim_end().ends_with("3 landing · 1 holds the lock")
                    && width(heading.trim_end()) == cols - 1,
                "at {cols}, the counts at the right edge: {heading}"
            );
            let waiter = row_of(&text, "note-tips");
            assert_eq!(
                tinted_end(&lines[waiter]),
                cols - 1,
                "at {cols}: {}",
                text[waiter]
            );
        }
        // From 160 the cells are the board's 13 wide and the worktree
        // stretches; at 120 they narrow to their words first.
        let cell_w = |cols: usize| {
            let (lines, _) = screen(&m, cols, 40);
            let text = texts(&lines);
            let row = &lines[row_of(&text, "note-tips")];
            row.spans
                .iter()
                .filter(|s| s.content.contains("waiting"))
                .map(|s| width(&s.content))
                .next()
                .unwrap()
        };
        assert_eq!(cell_w(240), CELL_MAX - 2);
        assert_eq!(cell_w(160), CELL_MAX - 2);
        assert!(cell_w(120) < CELL_MAX - 2, "{}", cell_w(120));
        // Narrower still, a waiting cell is ◌ alone, then the worktree
        // column is 20 wide; narrower than that is the list.
        let (lines, _) = screen(&m, 84, 40);
        let text = texts(&lines);
        assert!(text[row_of(&text, "note-tips")].contains("◌"), "{text:#?}");
        let (lines, _) = screen(&m, 60, 40);
        assert!(!texts(&lines).iter().any(|l| l.contains("leak check")));
    }

    #[test]
    fn the_chosen_landing_s_detail_says_what_it_waits_on_and_its_last_review() {
        let mut m = landing_board();
        let (lines, hits) = screen(&m, 160, 50);
        let text = texts(&lines).join("\n");
        for words in [
            "waits on",
            "nothing: it holds the lock",
            "applies what landed, then cleans up",
            "/w/note-stable-ids",
            "LAST REVIEW",
            "round 2 · codex",
            "No issues left.",
            "round 1 found The lock leaks on Esc · fixed by abc1234",
            "test line 30 ... ok",
            "go to its tab, move it in the queue",
            "✓ 412",
            "✓ 2 clean",
        ] {
            assert!(text.contains(words), "{words:?} in {text}");
        }
        let o = crate::mux::input::Key::parse("Enter").unwrap();
        assert!(hits.iter().any(|h| h.spot == Spot::Key(o)));
        // Under the mouse, or with Tab's focus on it, a keycap is lit.
        let lit = |m: &Mission| {
            screen(m, 160, 50)
                .0
                .iter()
                .flat_map(|l| l.spans.clone())
                .any(|s| {
                    s.content.contains(" go to its tab")
                        && s.style.add_modifier.contains(Modifier::BOLD)
                })
        };
        assert!(!lit(&m));
        m.hover = Some(Spot::Key(o));
        assert!(lit(&m));
        m.hover = None;
        m.focus = Some(Focus::Key(o));
        assert!(lit(&m));
        m.focus = None;
        // A waiter waits on the one holding the lock.
        m.cursor = 2;
        let text = texts(&screen(&m, 160, 50).0).join("\n");
        assert!(
            text.contains("note-stable-ids, which holds the lock · pushing"),
            "{text}"
        );
        assert!(
            !text.contains("down the queue"),
            "J and K are no keys: {text}"
        );
        // Under 140 columns the output is behind i, shown over the list.
        m.cursor = 1;
        let text = texts(&screen(&m, 130, 50).0).join("\n");
        assert!(
            !text.contains("test line 30") && text.contains("i  its last output here"),
            "{text}"
        );
        m.alone.insert(crate::mission::landing_view::ID);
        let text = texts(&screen(&m, 130, 50).0).join("\n");
        assert!(
            text.contains("test line 30 ... ok") && !text.contains("leak check"),
            "{text}"
        );
        // Output from tests run after the review is named for them.
        let mut t = landing_board();
        let landing = t
            .snap
            .views
            .iter_mut()
            .find(|v| v.id == crate::mission::landing_view::ID)
            .unwrap();
        landing.data.items[1].data["landing"]["record"]["output"]["of"] = "tests".into();
        let text = texts(&screen(&t, 160, 50).0).join("\n");
        assert!(
            text.contains("LAST TESTS")
                && text.contains("412 passed")
                && !text.contains("LAST REVIEW"),
            "{text}"
        );
        // Narrow enough for the plain list, it still shows over it.
        let text = texts(&screen(&m, 70, 50).0).join("\n");
        assert!(text.contains("test line 30 ... ok"), "{text}");
    }

    #[test]
    fn a_landing_s_worktree_under_the_home_is_written_from_tilde() {
        let mut m = landing_board();
        let landing = m
            .snap
            .views
            .iter_mut()
            .find(|v| v.id == crate::mission::landing_view::ID)
            .unwrap();
        let root = crate::paths::home().join("code/api/.claude/worktrees/stable-ids");
        landing.data.items[1].data["landing"]["root"] = root.to_string_lossy().into();
        let text = texts(&screen(&m, 160, 50).0).join("\n");
        assert!(
            text.contains("~/code/api/.claude/worktrees/stable-ids"),
            "{text}"
        );
    }

    #[test]
    fn a_landing_is_a_row_of_stage_cells_with_its_note_under_its_name() {
        let landing = |n: &str, holding: bool, place: Option<u64>, phase: Option<&str>| {
            Item::new(format!("land:/w/{n}"), format!("1. {n}"))
                .detail(if holding {
                    "landing · pushing · tab 3"
                } else {
                    "waiting · tab 4"
                })
                .data(serde_json::json!({ "landing": {
                    "holding": holding, "place": place, "phase": phase,
                } }))
        };
        let items = vec![
            landing_header("direct", "/r:direct", "switchboard · straight to main", 2),
            landing("note-stable-ids", true, None, Some("pushing")),
            landing("note-benchmark", false, Some(2), None),
        ];
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::landing_view::ID,
                "Landing",
                items,
            )],
        );
        m.view = 1;
        let (lines, _) = screen(&m, 140, 20);
        let text = texts(&lines);
        let at = text
            .iter()
            .position(|l| l.contains("switchboard · straight to main"))
            .unwrap();
        let heads = &text[at + 1];
        assert!(
            text[at + 2].starts_with("┄┄┄"),
            "the dashed rule under the heads"
        );
        assert!(
            heads.contains("worktree")
                && heads.contains("leak check")
                && heads.contains("landed")
                && heads.contains("cleaned up"),
            "{heads}"
        );
        let holder = &text[at + 3];
        assert!(
            holder.contains("note-stable-ids") && !holder.contains("1. "),
            "{holder}"
        );
        assert!(
            holder.contains("✓ held") && holder.contains("pushing…") && holder.contains("waiting"),
            "{holder}"
        );
        assert!(
            text[at + 4].contains("landing · pushing · tab 3"),
            "{}",
            text[at + 4]
        );
        assert!(text[at + 5].contains("2nd"), "{}", text[at + 5]);
        // Each cell is a run of its stage's background: pushing is blue.
        let pushing = lines[at + 3]
            .spans
            .iter()
            .find(|s| s.content.contains("pushing…"))
            .unwrap();
        assert_eq!(pushing.style.bg, Some(Tone::Working.tint(&Theme::DARK)));
        // At any width the cells stretch so the last one ends at the right
        // edge, its head centered over it.
        for cols in [140, 160, 240] {
            let (lines, _) = screen(&m, cols, 20);
            let holder = &lines[at + 3];
            let tinted = holder
                .spans
                .iter()
                .fold((0, 0), |(x, end), s| {
                    let next = x + width(&s.content);
                    (next, if s.style.bg.is_some() { next } else { end })
                })
                .1;
            assert_eq!(tinted, cols - 1, "at {cols}: {}", holder.text());
        }
        // A failed stage is a red cell with ✕ and the phase's words.
        let failing = Item::new("land:/w/x", "1. note-full-titles").data(serde_json::json!({
            "landing": { "holding": true, "phase": "tests failed 2 of 401" },
        }));
        let queued = |state: &str| {
            Item::new("https://pr/2031", "1. #2031 settings page").data(serde_json::json!({
                "queue": { "state": state, "position": 3 },
            }))
        };
        let more = vec![
            landing_header("direct", "/r:direct", "switchboard · straight to main", 1),
            failing,
            landing_header("github-queue", "/r:queue", "web-app · merge queue", 2),
            queued("QUEUED"),
            queued("UNMERGEABLE"),
        ];
        let mut f = mission(
            Vec::new(),
            vec![list_view(crate::mission::landing_view::ID, "Landing", more)],
        );
        f.view = 1;
        let (flines, _) = screen(&f, 140, 30);
        let ftext = texts(&flines);
        let row = ftext
            .iter()
            .position(|l| l.contains("note-full-titles"))
            .unwrap();
        let cell = flines[row]
            .spans
            .iter()
            .find(|s| s.content.contains("✕ 2 of 401"))
            .unwrap();
        assert_eq!(cell.style.bg, Some(Color::Indexed(52)));
        // A GitHub merge queue's PR is a row of that way's stages.
        let heads = ftext.iter().find(|l| l.contains("pull request")).unwrap();
        assert!(
            heads.contains("approved") && heads.contains("queued") && heads.contains("cleaned up"),
            "{heads}"
        );
        let pr = ftext
            .iter()
            .position(|l| l.contains("#2031 settings page"))
            .unwrap();
        assert!(
            ftext[pr].contains("✓ passed")
                && ftext[pr].contains("✓ approved")
                && ftext[pr].contains("3rd"),
            "{}",
            ftext[pr]
        );
        assert!(ftext[pr + 2].contains("✕ can't merge"), "{}", ftext[pr + 2]);
    }

    #[test]
    fn each_way_s_section_names_it_and_ends_in_landed_and_cleaned_up() {
        let mut ours = landing_header("switchboard-queue", "/r:prqueue", "switchboard", 2);
        ours.data["words"] = serde_json::json!(
            "lands by Switchboard's merge queue  ·  done when its PR merges on main, then cleaned up"
        );
        let in_train = Item::new("prqueue:/r:2040", "1. #2040 calendar RSVP")
            .detail("testing on ci/train-3 · tab 5")
            .data(serde_json::json!({ "prqueue": {
                "testing": true, "train": "ci/train-3", "place": 1,
                "record": { "review": { "clean_rounds": 2 } },
            } }));
        let merging = Item::new("prqueue:/r:2041", "3. #2041 merging")
            .detail("testing on ci/train-4 · tab 7")
            .data(serde_json::json!({ "prqueue": {
                "testing": true, "train": "ci/train-4", "place": 1, "passed": true,
            } }));
        let stuck = Item::new("prqueue:/r:2042", "4. #2042 stuck")
            .detail("testing on ci/train-6 · tab 8")
            .data(serde_json::json!({ "prqueue": {
                "testing": true, "train": "ci/train-6", "place": 1, "passed": true,
                "mergeFailures": 2,
            } }));
        let waiting = Item::new("prqueue:/r:219", "2. #219 tab colors")
            .detail("waiting · tab 6")
            .data(serde_json::json!({ "prqueue": { "testing": false, "place": 2 } }));
        let landed = Item::new("landed:@9", "3. #208 billing page")
            .detail("merged · cleaning up · tab 4")
            .data(
                serde_json::json!({ "landed": { "way": "switchboard-queue", "cleaning": true } }),
            );
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::landing_view::ID,
                "Landing",
                vec![ours, in_train, merging, stuck, waiting, landed],
            )],
        );
        m.view = 1;
        let text = texts(&screen(&m, 180, 20).0);
        let at = text
            .iter()
            .position(|l| l.contains("switchboard   lands by Switchboard's merge queue"))
            .unwrap_or_else(|| panic!("{text:#?}"));
        assert!(
            text[at].contains("done when its PR merges on main"),
            "{}",
            text[at]
        );
        let heads = &text[at + 1];
        for head in [
            "pull request",
            "review",
            "checks",
            "queued",
            "train",
            "landed",
            "cleaned up",
        ] {
            assert!(heads.contains(head), "{head}: {heads}");
        }
        let row = |name: &str| text.iter().position(|l| l.contains(name)).unwrap();
        let first = &text[row("#2040 calendar RSVP")];
        assert!(
            first.contains("✓ 2 clean")
                && first.contains("✓ passed")
                && first.contains("✓ 1st")
                && first.contains("testing"),
            "{first}"
        );
        assert!(text[row("#219 tab colors")].contains("2nd"));
        assert!(text[row("#2041 merging")].contains("confirming"));
        assert!(text[row("#2042 stuck")].contains("✕ not merged"));
        let merged = &text[row("#208 billing page")];
        assert!(
            merged.contains("✓ merged") && merged.contains("cleaning…"),
            "{merged}"
        );
    }
}

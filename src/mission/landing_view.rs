//! The Landing view (`MissionView`): what is landing in each repository,
//! its merge queue, and which tabs have them, from the Landing source;
//! there only while something lands, or while a client has it in front.
//! Each landing a row of stage cells, its way's columns, and the chosen
//! one's detail under the board; a row's menu moves it in Switchboard's
//! merge queue or takes it out, opens GitHub's, or goes to its tab. A
//! default branch whose full tests failed is a row of its own, leading its
//! section, whose menu goes on anyway (src/merge_queue/full.rs).

use ratatui::style::Style;
use ratatui::text::Span;
use std::path::PathBuf;

use serde_json::Value;

use super::choices::{Choice, Ctx, Do, choice, text};
use super::mission_view::{Asking, Canvas, Hints, MissionView};
use super::render::{ACCENT, Row, bold, fg};
use super::view_acts::{Facts, Whole};
use super::views::{self, Group, View, ViewId};
use super::{HitBox, Mission, Spot};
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
    /// Going on past failed full tests, and each repository's merge queue
    /// on GitHub.
    fn whole_acts(&self, items: &[Item], _shown: &[Item], f: &Facts) -> Vec<(String, Whole)> {
        if !f.github {
            return Vec::new();
        }
        let held = items.iter().filter_map(|i| {
            let act = go_on_anyway(&i.data["broken"])?;
            let repo = text(&i.data["broken"], "/repo");
            Some((format!("{GO_ON} in {repo}"), Whole::Do(act)))
        });
        let mut queues: Vec<&str> = items
            .iter()
            .filter_map(|i| i.data.pointer("/queue/queueUrl")?.as_str())
            .filter(|u| !u.is_empty())
            .collect();
        queues.sort_unstable();
        queues.dedup();
        let on_github = queues.iter().map(|url| {
            let label = match (queues.len(), repo_of_github(url)) {
                (1, _) | (_, None) => "Open the merge queue on GitHub".to_string(),
                (_, Some(repo)) => format!("Open {repo}'s merge queue on GitHub"),
            };
            (label, Whole::Do(Do::Open(url.to_string())))
        });
        held.chain(on_github).collect()
    }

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
        "There only while something lands, or a default branch's full tests have failed, whose row has \"Go on anyway\". A landing queue's row moves up, down or out from its menu; merge queues are asked of GitHub and hold everyone's PRs. Settings' \"Landing view\" (view_landing)."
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

    /// Its footer names no filter.
    fn hints(&self, _v: &View, _m: &Mission) -> Hints {
        Hints {
            rest: &[],
            ..Hints::default()
        }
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

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        super::render::list(v, c.cols, c.rows, m, 0, c.lines, c.hits);
    }

    /// The board of stage cells where it fits.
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
        if stage_board_fits(view, cols, m.snap.now_secs * 1000) {
            stage_rows(view, cols, rows, m, top_row, lines, hits);
            return true;
        }
        false
    }

    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        let mut out = Vec::new();
        if let Some(broken) = item.data.get("broken").filter(|b| b.is_object()) {
            let run = text(broken, "/url").to_string();
            let issue = text(broken, "/issueUrl").to_string();
            if !issue.is_empty() {
                out.push(choice('i', "Open the issue to fix it", Do::Open(issue)));
            }
            if !run.is_empty() {
                out.push(choice('o', "Open the failed run", Do::Open(run.clone())));
                out.push(choice('y', "Copy the run's link", Do::Copy(run)));
            }
            out.extend(go_on_anyway(broken).map(|act| choice('a', GO_ON, act)));
        } else if item.data.get("prqueue").is_some_and(Value::is_object) {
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

const GO_ON: &str = "Go on anyway: land and start other work";

/// Going on past the failure a row shows, while it holds anything.
fn go_on_anyway(broken: &Value) -> Option<Do> {
    (broken.get("held")?.as_bool()?).then(|| Do::GoOnAnyway {
        common: PathBuf::from(text(broken, "/common")),
        branch: text(broken, "/branch").to_string(),
    })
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
    if let Some(queue) = of("queue") {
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

/// A review round with its cap, `round 21 of 20`, as codex-review recorded
/// it (`round 3` from a build that recorded no cap).
fn round_of_cap(review: &serde_json::Value) -> String {
    let round = review["round"].as_u64().unwrap_or(1);
    match review["cap"].as_u64() {
        Some(cap) => format!("round {round} of {cap}"),
        None => format!("round {round}"),
    }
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

/// UX 2.0's Landing view: each repository's queue under its heading (how
/// it lands, its counts at the right edge) and the stages' names, each
/// worktree two lines, its name bold with a cell per stage, then a dim
/// note of where it is with each cell's note under it.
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
    let row_budget = budget;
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
    // C-d and C-u page by where each item was laid out.
    let heights: Vec<usize> = items.iter().map(height).collect();
    super::page::mark_heights(hits, top_row + lines.len(), budget, &heights, first);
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
                let first = "pull request";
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
}

/// `owner/name` of a github.com address.
fn repo_of_github(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://github.com/")?;
    let mut parts = rest.split('/');
    let (owner, name) = (parts.next()?, parts.next()?);
    (!owner.is_empty() && !name.is_empty()).then(|| format!("{owner}/{name}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::render::screen;
    use crate::mission::render::tests::{list_view, mission, texts};

    /// A Landing view's section heading for a repository landing `way`.
    fn landing_header(way: &str, id: &str, title: &str, count: usize) -> Item {
        let mut h = views::header(id, title, count);
        h.data["way"] = serde_json::json!(way);
        h
    }

    #[test]
    fn a_recorded_output_s_escape_sequences_are_shown_inert() {
        assert_eq!(
            printable("ok\u{1b}]52;c;aGk=\u{7}\tdone\u{9b}2J"),
            "ok]52;c;aGk= done2J"
        );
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

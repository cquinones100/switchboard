//! Mission control's Resources view (`MissionView`): the CPU and memory
//! each tab uses, as `resources` worked it out, sorted by CPU or memory
//! (its `m` menu), each row's menu going to its tab and ending its
//! heaviest processes, or stopping a queued build.
//!
//! It is drawn as a board (board 25 of the canvas, new with the port; the
//! tmux version drew it only as the table mission control's list still
//! draws below `BOARD_AT` columns): the whole computer at the top (its
//! CPU as a sparkline of the last two minutes, its memory as a meter, and
//! Switchboard's own CPU and memory), then a two-line row per tab with its
//! CPU, memory and process count, red past a core or 4 GB with a ✕ chip
//! saying why, its heaviest processes on the line under it, and its CPU and
//! memory over the last two minutes as sparklines at the right; the chosen
//! row opens to its heaviest processes as a tree. Between the two, the
//! queue for heavy work's slots, a column for each kind (board 80,
//! `slot_columns`), each holder and waiter one of the view's items.
//!
//! Everything comes from the view's data as `usage::resources` worked it
//! out off the server's task (`head`, and each item's `data`), so drawing
//! reads no process. The sparklines and the meter are image atoms
//! (`render::Image`), named by what they show so each reading replaces
//! them in place, and drawn as text where the terminal takes no images.

use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use serde_json::Value;

use super::{Usage, ViewKind};
use crate::items::{Item, Target, ViewData};
use crate::mission::choices::{self, Choice, Ctx, Do};
use crate::mission::mission_view::{Asking, Canvas, Hints, MissionView};
use crate::mission::render::{self, Image, Shape};
use crate::mission::views::{Group, View, ViewId};
use crate::mission::{HitBox, Mission, Spot};
use crate::mux::TabId;
use crate::mux::server::{ClientId, Server};
use crate::settings;
use crate::sidebar::render::Line;
use crate::sidebar::text::width;
use crate::ui::Theme;
use crate::ui::kit::{self, Col, Surface, Tone};
use crate::ui::when::{self, Said};
use crate::usage::resources::{CPU_HEAVY, MEMORY_HEAVY, bytes, is_slot};

/// The CPU and memory each tab uses.
pub const ID: ViewId = ViewId::new("resources");

/// Its `m` menu's one option of its own.
const SORT: &str = "sort";

/// The processes a row's menu offers to end: up to five heavier than this
/// CPU or memory, heaviest first.
const END_CPU: f64 = 1.0;
const END_MEMORY: f64 = 100.0 * 1024.0 * 1024.0;

pub struct ResourcesView;

impl MissionView for ResourcesView {
    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        ViewKind::Resources.title()
    }

    fn about(&self) -> &'static str {
        "the CPU and memory each tab uses"
    }

    fn detail(&self) -> &'static str {
        "Every process under a tab's panes counted, the heaviest tab first, read every three seconds while the view is in front, and once a minute for an app that follows the views. Enter goes to the tab. Settings' \"Resources\" (view_resources)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "cpu", "memory", "processes"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::System, 1)
    }

    fn data(&self, s: &mut Server, _asking: &Asking<'_>) -> Option<ViewData> {
        let kind = ViewKind::Resources;
        settings::is_on(kind.setting()).then(|| s.part::<Usage>().view(kind))
    }

    /// Figures, not things to deal with: nothing.
    fn nav(&self, _view: &View) -> (usize, Tone) {
        (0, Tone::Dim)
    }

    fn hints(&self, _v: &View, _m: &Mission) -> Hints {
        Hints {
            enter: "actions: go to the tab, end a process",
            ..Hints::default()
        }
    }

    /// The heaviest tab first, by what its `m` menu sorts by.
    fn order(&self, m: &Mission, items: &mut Vec<Item>) {
        m.resources_sort.sort(items);
    }

    /// Its processes are read while it shows (and once a minute for a
    /// frontend that follows the views).
    fn while_shown(&self, s: &mut Server) {
        s.with(|p: &mut Usage, ctx| p.want_view(ctx, ViewKind::Resources));
    }

    /// A reading moves the rows.
    fn follows_chosen(&self, _m: &Mission) -> bool {
        true
    }

    /// The board where it fits and there is something to show, else the
    /// table.
    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        if c.cols >= BOARD_AT && v.loaded && !v.data.items.is_empty() {
            board(v, c.cols, c.rows, m, c.lines, c.hits, c.meters);
        } else {
            render::list(v, c.cols, c.rows, m, 0, c.lines, c.hits);
        }
    }

    /// Going to the tab, then ending each of its heaviest processes, its
    /// CPU or memory in the label; a row of the queue for heavy work stops
    /// its command.
    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        let mut out = choices::target_choices(item, ctx);
        let text = |v: &Value, key: &str| v[key].as_str().unwrap_or("").to_string();
        if is_slot(item) {
            if let Some(pid) = item.data["pid"]
                .as_u64()
                .and_then(|p| u32::try_from(p).ok())
            {
                let command = text(&item.data, "command");
                out.push(choices::choice(
                    's',
                    format!("Stop {}", crate::slots::program_words(&command)),
                    Do::StopSlot { pid, command },
                ));
            }
            return out;
        }
        let Target::Tab(tab) = item.target else {
            return out;
        };
        let n = |p: &Value, key: &str| p[key].as_f64().unwrap_or(0.0);
        let weight = |p: &Value| n(p, "cpu") / CPU_HEAVY + n(p, "memory") / MEMORY_HEAVY as f64;
        let mut heavy: Vec<&Value> = item.data["tree"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| n(p, "cpu") > END_CPU || n(p, "memory") > END_MEMORY)
            .collect();
        heavy.sort_by(|a, b| weight(b).total_cmp(&weight(a)));
        for (p, key) in heavy.into_iter().zip(['1', '2', '3', '4', '5']) {
            let name = text(p, "name");
            let Some(pid) = p["pid"].as_u64().and_then(|p| u32::try_from(p).ok()) else {
                continue;
            };
            let figure = if n(p, "cpu") > END_CPU {
                format!("{:.0}%", n(p, "cpu"))
            } else {
                bytes(n(p, "memory") as u64)
            };
            out.push(choices::choice(
                key,
                format!("End {name} ({figure})"),
                Do::EndProcess { tab, pid, name },
            ));
        }
        out
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }

    fn view_acts(&self, _s: &Server, m: &Mission) -> Vec<(String, &'static str)> {
        let label = match m.resources_sort {
            Sort::Cpu => "Sort by memory",
            Sort::Memory => "Sort by CPU",
        };
        vec![(label.into(), SORT)]
    }

    fn view_act(&self, s: &mut Server, client: ClientId, act: &str) {
        if act == SORT
            && let Some(m) = s.mission_mut(client)
        {
            m.resources_sort = m.resources_sort.next();
        }
    }
}

/// The board needs this many columns; under it mission control's list
/// draws the table.
const BOARD_AT: usize = 136;

/// What the tabs are sorted by, as the view's `m` menu sets it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Sort {
    #[default]
    Cpu,
    Memory,
}

impl Sort {
    pub fn next(self) -> Sort {
        match self {
            Sort::Cpu => Sort::Memory,
            Sort::Memory => Sort::Cpu,
        }
    }

    /// The tabs heaviest first by this, after the queue's slot rows, which
    /// keep their order; the order the view gave breaks a tie.
    pub fn sort(self, items: &mut [Item]) {
        let key = |i: &Item| match self {
            Sort::Cpu => i.data["cpu"].as_f64().unwrap_or(0.0),
            Sort::Memory => i.data["memory"].as_f64().unwrap_or(0.0),
        };
        items.sort_by(|a, b| match (is_slot(a), is_slot(b)) {
            (true, true) => std::cmp::Ordering::Equal,
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            (false, false) => key(b).total_cmp(&key(a)),
        });
    }
}

/// The widest a tab's sparkline is; it holds the last two minutes.
const SPARK_W: usize = 20;

/// The whole computer's line from x 1, as board 45 lays it out: the CPU's
/// words, its sparkline, the memory's words and its meter, the sparkline
/// and the meter stretching into the rest by their widths at 160 (40 and
/// 30); on a narrow screen the meter goes.
fn top_columns(cols: usize, cpu: usize, memory: usize) -> Vec<Option<(usize, usize)>> {
    kit::columns(
        &[
            Col::Fixed {
                min: 0,
                natural: cpu,
                cap: 24,
            },
            Col::Stretch {
                weight: 40,
                min: 40,
                max: None,
            },
            Col::Fixed {
                min: 0,
                natural: memory,
                cap: 40,
            },
            Col::Stretch {
                weight: 30,
                min: 30,
                max: None,
            },
        ],
        cols.saturating_sub(2),
        2,
        &[3],
    )
    .into_iter()
    .map(|c| c.map(|(x, w)| (x + 1, w)))
    .collect()
}
/// The figures' columns.
const CPU_W: usize = 6;
const MEMORY_W: usize = 9;
const PROCS_W: usize = 6;
/// A tab's sparklines' tops: 160% CPU, 6 GB.
const CPU_MAX: f32 = 160.0;
const MEMORY_MAX: f32 = 6.0 * 1024.0 * 1024.0 * 1024.0;
/// The processes the chosen row's tree shows before "N more".
const TREE_SHOWN: usize = 4;
const NOTE: &str = "Memory is resident, so what two processes share counts in both. 100% CPU is one core, as top counts it.";

fn f(v: &Value, key: &str) -> f64 {
    v[key].as_f64().unwrap_or(0.0)
}

/// `38%`, `0.4%` under one.
fn percent(cpu: f64) -> String {
    if cpu < 1.0 && cpu > 0.0 {
        format!("{cpu:.1}%")
    } else {
        format!("{cpu:.0}%")
    }
}

/// `text` right-aligned in `cols`.
fn right(text: &str, cols: usize) -> String {
    format!("{}{text}", " ".repeat(cols.saturating_sub(width(text))))
}

/// The readings folded into at most `cols` values, each the highest of the
/// readings it stands for, so a sparkline narrower than the history still
/// spans all of it (the text form draws a value a column) and keeps a peak.
fn folded(values: &[f64], cols: usize) -> Vec<f64> {
    if values.len() <= cols || cols == 0 {
        return values.to_vec();
    }
    let per = values.len().div_ceil(cols);
    values
        .chunks(per)
        .map(|c| c.iter().copied().fold(0.0, f64::max))
        .collect()
}

/// The columns a row's figures and sparklines take after its name.
fn tail_w() -> usize {
    2 + CPU_W + 2 + MEMORY_W + 2 + PROCS_W + 3 + SPARK_W + 2 + SPARK_W + 1
}

/// A row's figures, each red past its limit: CPU, memory, processes.
fn figures(cpu: f64, memory: f64, procs: Option<u64>, theme: &Theme) -> Vec<Span<'static>> {
    let tone = |heavy: bool| {
        if heavy {
            Tone::Failed.bold(theme)
        } else {
            Tone::Text.style(theme)
        }
    };
    vec![
        Span::raw("  "),
        Span::styled(right(&percent(cpu), CPU_W), tone(cpu >= CPU_HEAVY)),
        Span::raw("  "),
        Span::styled(
            right(&bytes(memory as u64), MEMORY_W),
            tone(memory >= MEMORY_HEAVY as f64),
        ),
        Span::raw("  "),
        Span::styled(
            right(&procs.map(|n| n.to_string()).unwrap_or_default(), PROCS_W),
            Tone::Dim.style(theme),
        ),
    ]
}

/// What a line of the list is: a row's first line (with the item whose
/// sparklines it carries), or any other line, with what a click on it
/// chooses.
struct Entry {
    spans: Vec<Span<'static>>,
    spot: Option<Spot>,
    sparks: Option<usize>,
}

/// The chosen row's processes as a tree: the heaviest `TREE_SHOWN` in the
/// order the walk from its panes met them, each indented by its depth with
/// its CPU and memory in the columns, then how many more and their names.
fn tree_lines(item: &Item, name_w: usize, theme: &Theme) -> Vec<Vec<Span<'static>>> {
    let tree: Vec<&Value> = item.data["tree"]
        .as_array()
        .map(|t| t.iter().collect())
        .unwrap_or_default();
    let weight = |p: &Value| f(p, "cpu") / CPU_HEAVY + f(p, "memory") / MEMORY_HEAVY as f64;
    let mut heaviest: Vec<usize> = (0..tree.len()).collect();
    heaviest.sort_by(|&a, &b| weight(tree[b]).total_cmp(&weight(tree[a])));
    heaviest.truncate(TREE_SHOWN);
    heaviest.sort_unstable();
    let mut out = Vec::new();
    for &at in &heaviest {
        let p = tree[at];
        let depth = p["depth"].as_u64().unwrap_or(0) as usize;
        let name = p["name"].as_str().unwrap_or("?");
        let lead = format!("    {}├ ", "  ".repeat(depth.min(6)));
        let room = name_w.saturating_sub(width(&lead));
        let mut spans = vec![
            Span::styled(lead, Style::new().fg(kit::border(theme))),
            Span::styled(
                crate::sidebar::text::cut(name, room),
                Tone::Text.style(theme),
            ),
        ];
        spans = kit::fit(spans, name_w, Style::new());
        spans.extend(figures(f(p, "cpu"), f(p, "memory"), None, theme));
        out.push(spans);
    }
    if tree.len() > heaviest.len() {
        let mut rest: Vec<&str> = Vec::new();
        for (at, p) in tree.iter().enumerate() {
            let name = p["name"].as_str().unwrap_or("?");
            if !heaviest.contains(&at) && !rest.contains(&name) {
                rest.push(name);
            }
        }
        let names = rest.iter().take(3).copied().collect::<Vec<_>>().join(", ");
        let more = if rest.len() > 3 { ", …" } else { "" };
        out.push(vec![Span::styled(
            format!("    {} more: {names}{more}", tree.len() - heaviest.len()),
            Tone::Dim.style(theme),
        )]);
    }
    out
}

/// The queue for heavy work above the table (board 80): a column for each
/// kind, headed by its name and "N of cap held" (in the working tone when
/// every slot is held), listing the holders, a line for each free slot,
/// then who waits in the order they came, else "nothing waits". A holder
/// or waiter is one of the view's items, chosen, lit and clicked as a row
/// is; with the queue off nothing is drawn.
fn slot_columns(
    view: &View,
    cols: usize,
    rows: usize,
    m: &Mission,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
) {
    let theme = &m.snap.theme;
    let Some(kinds) = view.data.head["slots"].as_array().filter(|k| !k.is_empty()) else {
        return;
    };
    let cursor = usize::try_from(m.cursor).ok();
    let tabs = if m.snap.all_tabs.is_empty() {
        &m.snap.tabs
    } else {
        &m.snap.all_tabs
    };
    let now = m.snap.rules.now_secs();
    // At most a third of the screen under the headings, so the table
    // keeps its room however many wait.
    let body = (rows / 3).max(4);
    let gap = 2;
    let col_w = cols.saturating_sub(2 + gap * (kinds.len() - 1)) / kinds.len();
    // Each column's lines: its spans, and the item a click on it chooses.
    let mut columns: Vec<Vec<(Vec<Span<'static>>, Option<usize>)>> = Vec::new();
    let mut laid: Vec<(usize, i32)> = Vec::new();
    for k in kinds {
        let kind = k["kind"].as_str().unwrap_or("");
        let cap = k["cap"].as_u64().unwrap_or(0) as usize;
        let held = k["held"].as_u64().unwrap_or(0) as usize;
        let mut out = Vec::new();
        let count = format!("{held} of {cap} held");
        let heading = k["heading"].as_str().unwrap_or("").to_uppercase();
        let at = kit::columns(
            &[
                Col::Stretch {
                    weight: 1,
                    min: 0,
                    max: None,
                },
                Col::Right {
                    natural: width(&count),
                    cap: 16,
                },
            ],
            col_w.saturating_sub(1),
            1,
            &[],
        );
        let mut head = Vec::new();
        if let Some(place) = at[0] {
            kit::place(
                &mut head,
                vec![Span::styled(heading, Tone::Dim.bold(theme))],
                place,
            );
        }
        if let Some(place) = at[1] {
            let tone = if held >= cap {
                Tone::Working
            } else {
                Tone::Dim
            };
            kit::place(
                &mut head,
                vec![Span::styled(count, tone.style(theme))],
                place,
            );
        }
        out.push((kit::row(head, col_w, false, theme), None));
        let rows: Vec<(usize, &Item)> = view
            .data
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.data["slot"].as_str() == Some(kind))
            .collect();
        let row_of = |at: usize, item: &Item| {
            let d = &item.data;
            let waits = d["waiting"].as_bool().unwrap_or(false);
            let (number, name) = item
                .title
                .split_once(' ')
                .unwrap_or(("", item.title.as_str()));
            let color = match item.target {
                crate::items::Target::Tab(t) => {
                    tabs.iter().find(|x| x.id == t).and_then(|t| t.color)
                }
                _ => None,
            }
            .map(ratatui::style::Color::from)
            .unwrap_or(theme.bright);
            let middle = if waits {
                Span::styled(
                    crate::slots::ordinal(d["place"].as_u64().unwrap_or(0) as usize),
                    Tone::Working.style(theme),
                )
            } else {
                Span::styled(
                    crate::slots::program_words(d["command"].as_str().unwrap_or("")),
                    Tone::Dim.style(theme),
                )
            };
            let how_long = when::ago(d["since"].as_i64(), now, Said::Short);
            let at_cols = kit::columns(
                &[
                    Col::Fixed {
                        min: 1,
                        natural: 1,
                        cap: 1,
                    },
                    Col::Fixed {
                        min: 1,
                        natural: width(number),
                        cap: 4,
                    },
                    Col::Stretch {
                        weight: 1,
                        min: 4,
                        max: None,
                    },
                    Col::Fixed {
                        min: 0,
                        natural: width(&middle.content),
                        cap: 14,
                    },
                    Col::Right {
                        natural: width(&how_long),
                        cap: 8,
                    },
                ],
                col_w.saturating_sub(1),
                1,
                &[3],
            );
            let parts = [
                vec![kit::mark(
                    if waits {
                        kit::Mark::Slot
                    } else {
                        kit::Mark::Working
                    },
                    0,
                    theme,
                )],
                vec![Span::styled(
                    number.to_string(),
                    Style::new().fg(color).add_modifier(Modifier::BOLD),
                )],
                vec![Span::styled(name.to_string(), Tone::Text.style(theme))],
                vec![middle],
                vec![Span::styled(how_long, Tone::Dim.style(theme))],
            ];
            let mut spans = Vec::new();
            for (part, place) in parts.into_iter().zip(at_cols) {
                if let Some(place) = place {
                    kit::place(&mut spans, part, place);
                }
            }
            let chosen = cursor == Some(at);
            let mut spans = kit::row(spans, col_w, chosen, theme);
            if m.hover == Some(Spot::Index(at as isize)) && !chosen {
                let bg = Surface::Panel.color(theme);
                spans = spans
                    .into_iter()
                    .map(|s| Span::styled(s.content, s.style.bg(bg)))
                    .collect();
            }
            (spans, Some(at))
        };
        let (waiters, holders): (Vec<_>, Vec<_>) = rows
            .into_iter()
            .partition(|(_, i)| i.data["waiting"].as_bool().unwrap_or(false));
        for &(at, item) in &holders {
            out.push(row_of(at, item));
        }
        // Free and waiting by the whole queue, not the rows a filter left.
        for _ in held..cap {
            out.push((
                kit::row(
                    vec![Span::styled("· a free slot", Tone::Faint.style(theme))],
                    col_w,
                    false,
                    theme,
                ),
                None,
            ));
        }
        for &(at, item) in &waiters {
            out.push(row_of(at, item));
        }
        if k["waiting"].as_u64().unwrap_or(0) == 0 {
            out.push((
                kit::row(
                    vec![Span::styled("nothing waits", Tone::Faint.style(theme))],
                    col_w,
                    false,
                    theme,
                ),
                None,
            ));
        }
        // Where C-d and C-u count each slot from: its row under the
        // heading, those the column scrolled past included.
        let first = fit_first(&out, body, cursor);
        for (r, (_, at)) in out.iter().skip(1).enumerate() {
            if let Some(at) = at {
                laid.push((*at, r as i32 - first as i32));
            }
        }
        columns.push(fit_rows(out, body, cursor, theme, col_w));
    }
    let height = columns.iter().map(Vec::len).max().unwrap_or(0);
    {
        use crate::mission::page::{Paged, Stop, mark};
        let y = lines.len() + 1;
        let rows = body.min(height.saturating_sub(1)) as u16;
        hits.push(mark(y, Paged::Rows { panel: false, rows }));
        for (at, row) in laid {
            let stop = Stop::Row(at as isize);
            hits.push(mark(y, Paged::Stop { stop, row }));
        }
    }
    for y in 0..height {
        let mut line = vec![Span::raw(" ")];
        for (i, column) in columns.iter().enumerate() {
            let x = 1 + i * (col_w + gap);
            if let Some((spans, item)) = column.get(y) {
                kit::place(&mut line, spans.clone(), (x, col_w));
                if let Some(at) = item {
                    hits.push(HitBox {
                        y: lines.len() as u16,
                        x0: x as u16,
                        x1: (x + col_w).saturating_sub(1) as u16,
                        spot: Spot::Index(*at as isize),
                    });
                }
            }
        }
        lines.push(Line {
            spans: kit::fit(line, cols, Style::new()),
            fill: None,
        });
    }
    lines.push(Line {
        spans: vec![kit::rule(cols, theme)],
        fill: None,
    });
}

/// The first of a slot column's lines under its heading that `fit_rows`
/// shows.
fn fit_first(
    lines: &[(Vec<Span<'static>>, Option<usize>)],
    body: usize,
    cursor: Option<usize>,
) -> usize {
    if lines.len() <= body + 1 {
        return 0;
    }
    let shown = body - 1;
    let chosen = lines[1..]
        .iter()
        .position(|(_, at)| at.is_some() && *at == cursor);
    chosen.map_or(0, |c| (c + 1).saturating_sub(shown))
}

/// A slot column's lines within `body` lines under its heading: those
/// round the chosen row when it is in the column, else from the top, and
/// a faint line saying how many more are past the end.
fn fit_rows(
    lines: Vec<(Vec<Span<'static>>, Option<usize>)>,
    body: usize,
    cursor: Option<usize>,
    theme: &Theme,
    col_w: usize,
) -> Vec<(Vec<Span<'static>>, Option<usize>)> {
    if lines.len() <= body + 1 {
        return lines;
    }
    let first = fit_first(&lines, body, cursor);
    let mut lines = lines.into_iter();
    let head = lines.next().into_iter();
    let rest: Vec<_> = lines.collect();
    let shown = body - 1;
    let past = rest.len() - first - shown;
    let more = if past > 0 {
        Some((
            kit::row(
                vec![Span::styled(
                    format!("… {past} more"),
                    Tone::Faint.style(theme),
                )],
                col_w,
                false,
                theme,
            ),
            None,
        ))
    } else {
        None
    };
    head.chain(rest.into_iter().skip(first).take(shown))
        .chain(more)
        .collect()
}

/// The board, from the bar down to the footer: `lines` gets its lines,
/// `hits` where a click on a row lands, and `images` the sparklines and the
/// meter to place over them.
fn board(
    view: &View,
    cols: usize,
    rows: usize,
    m: &Mission,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
    images: &mut Vec<Image>,
) {
    let theme = &m.snap.theme;
    let line = |spans: Vec<Span<'static>>| Line {
        spans: kit::fit(spans, cols, Style::new()),
        fill: None,
    };
    let head = &view.data.head;
    // The whole computer.
    if head["cores"].is_number() {
        let top = lines.len();
        let cpu = head["cpu"].as_f64();
        let cores = head["cores"].as_u64().unwrap_or(1);
        let cpu_words = vec![
            Span::styled("CPU ", Tone::Text.bold(theme)),
            Span::styled(
                cpu.map_or("…".into(), |c| format!("{c:.0}%")),
                Tone::Text.bold(theme),
            ),
            Span::styled(
                format!(" of {cores} core{}", if cores == 1 { "" } else { "s" }),
                Tone::Dim.style(theme),
            ),
        ];
        let used = f(head, "memoryUsed");
        let total = f(head, "memoryTotal");
        let memory_words = vec![
            Span::styled("Memory ", Tone::Text.bold(theme)),
            Span::styled(bytes(used as u64), Tone::Text.bold(theme)),
            Span::styled(
                format!(" of {}", bytes(total as u64)),
                Tone::Dim.style(theme),
            ),
        ];
        let own = format!(
            "Switchboard itself: {} CPU, {}",
            percent(f(head, "ownCpu")),
            bytes(f(head, "ownMemory") as u64)
        );
        let words_w = |spans: &[Span]| spans.iter().map(|s| width(&s.content)).sum::<usize>();
        let at = top_columns(
            cols,
            words_w(&cpu_words),
            words_w(&memory_words).max(width(&own)),
        );
        let (spark, words) = (at[1].unwrap_or((23, 40)), at[2].unwrap_or((69, 32)));
        let mut first = vec![Span::raw(" ")];
        if let Some(col) = at[0] {
            kit::place(&mut first, cpu_words, col);
        }
        kit::place(&mut first, memory_words, words);
        let mut second = Vec::new();
        kit::place(
            &mut second,
            vec![Span::styled(own, Tone::Dim.style(theme))],
            words,
        );
        let mut third = Vec::new();
        kit::place(
            &mut third,
            vec![Span::styled("the last 2 minutes", Tone::Faint.style(theme))],
            spark,
        );
        lines.push(line(first));
        lines.push(line(second));
        lines.push(line(third));
        let bars: Vec<crate::ui::images::Bar> = head["cpuHistory"]
            .as_array()
            .map(|h| {
                h.iter()
                    .map(|v| vec![(v.as_f64().unwrap_or(0.0) as f32, Tone::Working.fg(theme))])
                    .collect()
            })
            .unwrap_or_default();
        images.push(Image {
            name: "resources/cpu".into(),
            x: spark.0 as u16,
            y: top as u16,
            width: spark.1 as u16,
            height: 2,
            shape: Shape::Series {
                bars,
                max: 100.0,
                over: None,
                marks: Default::default(),
            },
        });
        if total > 0.0
            && let Some((x, w)) = at[3]
        {
            let frac = (used / total) as f32;
            let tone = if frac >= 0.9 {
                Tone::Failed
            } else if frac >= 0.75 {
                Tone::Needs
            } else {
                Tone::Done
            };
            images.push(Image {
                name: "resources/memory".into(),
                x: x as u16,
                y: top as u16,
                width: w as u16,
                height: 1,
                shape: Shape::Meter {
                    frac,
                    color: tone.fg(theme),
                    tick: None,
                },
            });
        }
        lines.push(line(vec![kit::rule(cols, theme)]));
    }
    slot_columns(view, cols, rows, m, lines, hits);
    // The table's heads, the sorted column's lit.
    let name_w = cols.saturating_sub(tail_w() + 1);
    let lit = |on: bool| {
        if on {
            Tone::Accent.bold(theme)
        } else {
            Tone::Dim.bold(theme)
        }
    };
    let sort = m.resources_sort;
    let heads = vec![
        Span::raw(" "),
        Span::styled(format!("{:<name_w$}", "TAB"), lit(false)),
        Span::raw("  "),
        Span::styled(right("CPU", CPU_W), lit(sort == Sort::Cpu)),
        Span::raw("  "),
        Span::styled(right("MEMORY", MEMORY_W), lit(sort == Sort::Memory)),
        Span::raw("  "),
        Span::styled(right("PROCS", PROCS_W), lit(false)),
        Span::raw("   "),
        Span::styled(format!("{:<SPARK_W$}", "CPU, LAST 2 MINUTES"), lit(false)),
        Span::raw("  "),
        Span::styled("MEMORY", lit(false)),
    ];
    lines.push(line(heads));
    lines.push(line(vec![Span::raw(" "), kit::head_rule(cols - 2, theme)]));
    // The rows.
    let cursor = usize::try_from(m.cursor).ok();
    let tabs = if m.snap.all_tabs.is_empty() {
        &m.snap.tabs
    } else {
        &m.snap.all_tabs
    };
    let mut entries: Vec<Entry> = Vec::new();
    let mut chosen_end = 0;
    for (at, item) in view.data.items.iter().enumerate() {
        if is_slot(item) {
            continue;
        }
        let chosen = cursor == Some(at);
        let spot = Some(Spot::Index(at as isize));
        let hover = m.hover == Some(Spot::Index(at as isize));
        let d = &item.data;
        let tab = match item.target {
            crate::items::Target::Tab(t) => tabs.iter().find(|x| x.id == t),
            _ => None,
        };
        let (number, name) = item
            .title
            .split_once(' ')
            .unwrap_or(("", item.title.as_str()));
        let color = tab
            .and_then(|t| t.color)
            .map(ratatui::style::Color::from)
            .unwrap_or(theme.bright);
        let mut left = vec![
            Span::styled(
                format!("{number} "),
                Style::new().fg(color).add_modifier(Modifier::BOLD),
            ),
            Span::styled(name.to_string(), Tone::Text.bold(theme)),
        ];
        left = kit::fit(left, name_w, Style::new());
        left.extend(figures(
            f(d, "cpu"),
            f(d, "memory"),
            d["processes"].as_u64(),
            theme,
        ));
        // The chip leads, so long process names are what gets cut.
        let mut under = vec![Span::raw("  ")];
        if let Some(why) = d["why"].as_str() {
            under.extend(kit::chip(
                &format!("✕ {why}"),
                Tone::Failed,
                m.snap.caps,
                theme,
            ));
            under.push(Span::raw(" "));
        }
        // What it waits for in the queue for heavy work leads what runs.
        let busiest = d["busiest"].as_str().unwrap_or("");
        let runs = match d["waiting"].as_str() {
            Some(waiting) if busiest.is_empty() => waiting.to_string(),
            Some(waiting) => format!("{waiting} · {busiest}"),
            None => busiest.to_string(),
        };
        under.push(Span::styled(runs, Tone::Dim.style(theme)));
        let under = kit::fit(under, name_w + tail_w() - SPARK_W * 2 - 4, Style::new());
        let shade = |spans: Vec<Span<'static>>| -> Vec<Span<'static>> {
            let spans = kit::row(spans, cols - 1, chosen, theme);
            if hover && !chosen {
                let bg = Surface::Panel.color(theme);
                spans
                    .into_iter()
                    .map(|s| Span::styled(s.content, s.style.bg(bg)))
                    .collect()
            } else {
                spans
            }
        };
        entries.push(Entry {
            spans: shade(left),
            spot,
            sparks: Some(at),
        });
        entries.push(Entry {
            spans: shade(under),
            spot,
            sparks: None,
        });
        if chosen {
            for spans in tree_lines(item, name_w, theme) {
                entries.push(Entry {
                    spans: shade(spans),
                    spot,
                    sparks: None,
                });
            }
            chosen_end = entries.len();
        }
    }
    let top = lines.len();
    // Two lines for the note under the table.
    let room = rows.saturating_sub(1 + top + 2);
    let first = chosen_end.saturating_sub(room);
    // C-d and C-u page the table by its rows, a chosen tab's tree among
    // them, and where each tab was laid out, those scrolled past included.
    {
        use crate::mission::page::{Paged, Stop, mark};
        hits.push(mark(
            top,
            Paged::Rows {
                panel: false,
                rows: room as u16,
            },
        ));
        let mut seen = std::collections::BTreeSet::new();
        for (at, e) in entries.iter().enumerate() {
            if let Some(Spot::Index(i)) = e.spot
                && seen.insert(i)
            {
                let (stop, row) = (Stop::Row(i), at as i32 - first as i32);
                hits.push(mark(top, Paged::Stop { stop, row }));
            }
        }
    }
    let shown: Vec<&Entry> = entries.iter().skip(first).take(room).collect();
    for (i, e) in shown.iter().enumerate() {
        let y = top + i;
        if let Some(spot) = e.spot {
            hits.push(HitBox {
                y: y as u16,
                x0: 0,
                x1: cols.saturating_sub(1) as u16,
                spot,
            });
        }
        // A row's sparklines take its two lines, at the right.
        if let Some(at) = e.sparks
            && i + 1 < shown.len()
        {
            let item = &view.data.items[at];
            let d = &item.data;
            let series = |key: &str, tone: Tone| -> Vec<crate::ui::images::Bar> {
                let values: Vec<f64> = d[key]
                    .as_array()
                    .map(|h| h.iter().map(|v| v.as_f64().unwrap_or(0.0)).collect())
                    .unwrap_or_default();
                folded(&values, SPARK_W)
                    .into_iter()
                    .map(|v| vec![(v as f32, tone.fg(theme))])
                    .collect()
            };
            let x = 1 + name_w + 2 + CPU_W + 2 + MEMORY_W + 2 + PROCS_W + 3;
            let id = match item.target {
                crate::items::Target::Tab(TabId(n)) => n.to_string(),
                _ => item.id.clone(),
            };
            images.push(Image {
                name: format!("resources/{id}/cpu"),
                x: x as u16,
                y: y as u16,
                width: SPARK_W as u16,
                height: 2,
                shape: Shape::Series {
                    bars: series("cpuHistory", Tone::Working),
                    max: CPU_MAX,
                    over: Some(CPU_HEAVY as f32),
                    marks: Default::default(),
                },
            });
            images.push(Image {
                name: format!("resources/{id}/memory"),
                x: (x + SPARK_W + 2) as u16,
                y: y as u16,
                width: SPARK_W as u16,
                height: 2,
                shape: Shape::Series {
                    bars: series("memoryHistory", Tone::Landing),
                    max: MEMORY_MAX,
                    over: Some(MEMORY_HEAVY as f32),
                    marks: Default::default(),
                },
            });
        }
        lines.push(Line {
            spans: e.spans.clone(),
            fill: None,
        });
    }
    for _ in shown.len()..room {
        lines.push(line(Vec::new()));
    }
    lines.push(line(Vec::new()));
    lines.push(line(vec![Span::styled(
        format!(" {NOTE}"),
        Tone::Faint.style(theme),
    )]));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::render::tests::{mission, tab, texts};
    use crate::mission::render::{drawn, screen};
    use crate::sidebar::model::tests::rules;

    #[test]
    fn resources_lists_each_kind_of_slot_its_holders_free_slots_and_waiters() {
        use crate::mux::PaneId;
        use crate::slots::{Board, Hold, Kind, Use};
        use crate::usage::resources::{self, History, Proc, TabPanes};
        let now = rules().now_secs();
        let tabs = [
            TabPanes {
                tab: TabId(7),
                index: 7,
                name: "rust notes".into(),
                pids: vec![700],
            },
            TabPanes {
                tab: TabId(3),
                index: 3,
                name: "uncommitted".into(),
                pids: vec![300],
            },
        ];
        let list = vec![
            Proc {
                pid: 700,
                ppid: 1,
                name: "zsh".into(),
                command: String::new(),
                cpu: 0.0,
                memory: 1 << 20,
            },
            Proc {
                pid: 300,
                ppid: 1,
                name: "zsh".into(),
                command: String::new(),
                cpu: 0.0,
                memory: 1 << 20,
            },
        ];
        let mut data = resources::view(&tabs, Some(&list), Some(1), &History::default(), None);
        let mut board = Board::default();
        let report = |pid, pane, kind, hold, command: &str| Use {
            pid,
            child: None,
            pane: PaneId(pane),
            kind,
            hold,
            since: now - 130,
            came: pid as i64,
            command: command.into(),
        };
        board.report(report(
            1,
            7,
            Kind::Build,
            Hold::Holding { index: 0, cap: 1 },
            "cargo build",
        ));
        board.report(report(
            2,
            3,
            Kind::Build,
            Hold::Waiting,
            "cargo check --all",
        ));
        let tab_of = |p: PaneId| Some((TabId(p.0), p.0 as usize, format!("tab {}", p.0)));
        resources::with_slots(&mut data, &board.kinds(|_| 1), tab_of, now);
        let view = View {
            id: ID,
            title: "Resources".into(),
            data,
            loaded: true,
        };
        let mut m = mission(
            vec![tab(7, "rust notes"), tab(3, "uncommitted")],
            vec![view],
        );
        m.view = 1;
        Sort::Cpu.sort(&mut m.snap.views[0].data.items);
        m.cursor = 1;
        let (lines, hits, _, _) = drawn(&m, 160, 30);
        let text = texts(&lines);
        let all = text.join("\n");
        let at = |has: &str| {
            text.iter()
                .position(|l| l.contains(has))
                .unwrap_or_else(|| panic!("{has}: {all}"))
        };
        let head = at("BUILDS");
        assert!(text[head].contains("1 of 1 held"), "{all}");
        assert!(
            text[head].contains("TEST RUNS") && text[head].contains("0 of 1 held"),
            "{all}"
        );
        assert!(
            text[head + 1].contains("7 tab 7") && text[head + 1].contains("cargo build"),
            "{all}"
        );
        assert!(
            text[head + 1].contains("· a free slot"),
            "the test runs' free slot: {all}"
        );
        let waiter = at("◌ 3 tab 3");
        assert!(
            text[waiter].contains("1st") && text[waiter].contains("2m"),
            "{all}"
        );
        assert!(all.contains("nothing waits"), "{all}");
        // The waiter is the chosen row, and a click on it chooses it.
        assert!(text[waiter].contains('▌'), "{all}");
        assert!(
            hits.iter()
                .any(|h| h.y as usize == waiter && h.spot == Spot::Index(1))
        );
        // Its tab's row in the table says what it waits for.
        assert!(
            all.contains("cargo check, waiting for a build slot"),
            "{all}"
        );
        assert!(
            !all.contains("CPU …"),
            "no reading of the computer yet: {all}"
        );
    }

    #[test]
    fn resources_is_a_board_of_the_computer_and_each_tab() {
        use crate::usage::resources::{self, History, Proc, TabPanes, Top};
        let proc = |pid, ppid, name: &str, cpu, memory| Proc {
            pid,
            ppid,
            name: name.into(),
            command: String::new(),
            cpu,
            memory,
        };
        let list = vec![
            proc(100, 1, "zsh", 0.0, 2 << 20),
            proc(101, 100, "node", 120.0, 900 << 20),
            proc(102, 101, "sh", 0.0, 1 << 20),
            proc(103, 101, "esbuild", 4.0, 300 << 20),
            proc(104, 100, "git", 0.0, 10 << 20),
            proc(105, 100, "cat", 0.0, 1 << 20),
            proc(200, 1, "zsh", 0.5, 3 << 20),
        ];
        let tabs = [
            TabPanes {
                tab: TabId(1),
                index: 1,
                name: "calm".into(),
                pids: vec![200],
            },
            TabPanes {
                tab: TabId(3),
                index: 3,
                name: "build".into(),
                pids: vec![100],
            },
        ];
        let mut history = History::default();
        let now = std::time::Instant::now();
        history.add(
            now,
            &resources::tab_usage(&tabs, &list),
            Some((38.0, 21 << 30)),
        );
        let top = Top {
            cpu: Some(38.0),
            cores: 10,
            memory_used: 21 << 30,
            memory_total: 32 << 30,
            own_cpu: 2.0,
            own_memory: 84 << 20,
        };
        let data = resources::view(&tabs, Some(&list), Some(1), &history, Some(&top));
        let view = View {
            id: ID,
            title: "Resources".into(),
            data,
            loaded: true,
        };
        let mut m = mission(vec![tab(1, "calm"), tab(3, "build")], vec![view]);
        m.view = 1;
        // The snapshot's CPU order, as the server sorts it for the client.
        Sort::Cpu.sort(&mut m.snap.views[0].data.items);
        m.cursor = 0;
        let (lines, hits, images, _) = drawn(&m, 160, 30);
        let menu = crate::mux::input::Key::parse("m").unwrap();
        assert!(
            hits.iter().any(|h| h.spot == Spot::Key(menu)),
            "the footer's m takes a click"
        );
        let text = texts(&lines);
        let all = text.join("\n");
        assert!(all.contains("CPU 38% of 10 cores"), "{all}");
        assert!(all.contains("Memory 21.0 GB of 32.0 GB"), "{all}");
        assert!(all.contains("Switchboard itself: 2% CPU, 84 MB"), "{all}");
        assert!(all.contains("CPU, LAST 2 MINUTES"), "{all}");
        let build = text
            .iter()
            .position(|l| l.contains("3 build"))
            .expect("build's row");
        assert!(text[build].contains("124%"), "{}", text[build]);
        assert!(text[build + 1].contains("node 120%"), "{}", text[build + 1]);
        assert!(
            text[build + 1].contains("✕ a core pegged"),
            "{}",
            text[build + 1]
        );
        // The chosen row's tree: its four heaviest, then the rest.
        assert!(text[build + 2].contains("├ zsh"), "{all}");
        assert!(text[build + 3].contains("  ├ node"), "{all}");
        assert!(text[build + 6].contains("2 more: sh, cat"), "{all}");
        let calm = text
            .iter()
            .position(|l| l.contains("1 calm"))
            .expect("calm's row");
        assert!(calm > build + 6);
        assert!(all.contains("Memory is resident"), "{all}");
        // One CPU and one memory sparkline a row, and the top's two.
        let named = |n: &str| images.iter().filter(|i| i.name == n).count();
        assert_eq!(named("resources/3/cpu"), 1);
        assert_eq!(named("resources/3/memory"), 1);
        assert_eq!(named("resources/1/cpu"), 1);
        assert_eq!(named("resources/1/memory"), 1);
        assert_eq!(named("resources/cpu"), 1);
        assert_eq!(
            images
                .iter()
                .find(|i| i.name == "resources/memory")
                .and_then(|i| i.frac()),
            Some(21.0 / 32.0)
        );
        // At any width the computer's memory meter ends at the right edge,
        // its CPU sparkline stretching too.
        for cols in [136, 160, 240] {
            m.size = (cols as u16, 30);
            let (_, _, images, _) = drawn(&m, cols, 30);
            let image = |n: &str| images.iter().find(|i| i.name == n).unwrap();
            let meter = image("resources/memory");
            assert_eq!((meter.x + meter.width) as usize, cols - 1, "at {cols}");
            assert!(image("resources/cpu").width >= 40, "at {cols}");
        }
        m.size = (160, 30);
        // Narrower, the table.
        let (lines, _) = screen(&m, 120, 30);
        assert!(texts(&lines).iter().any(|l| l.contains("% CPU")));
    }

    #[test]
    fn a_long_slot_column_shows_a_window_round_the_chosen_row_and_how_many_more() {
        let theme = Theme::DARK;
        let line = |n: usize| (vec![Span::raw(format!("row {n}"))], Some(n));
        let mut column = vec![(vec![Span::raw("BUILDS")], None)];
        column.extend((0..20).map(line));
        let text = |lines: &[(Vec<Span<'static>>, Option<usize>)]| -> Vec<String> {
            lines
                .iter()
                .map(|(spans, _)| {
                    spans
                        .iter()
                        .map(|s| s.content.to_string())
                        .collect::<String>()
                        .trim()
                        .to_string()
                })
                .collect()
        };
        let top = text(&fit_rows(column.clone(), 4, None, &theme, 30));
        assert_eq!(top, ["BUILDS", "row 0", "row 1", "row 2", "… 17 more"]);
        let lower = text(&fit_rows(column.clone(), 4, Some(10), &theme, 30));
        assert_eq!(lower, ["BUILDS", "row 8", "row 9", "row 10", "… 9 more"]);
        let short = text(&fit_rows(column[..4].to_vec(), 4, None, &theme, 30));
        assert_eq!(short.len(), 4);
    }

    #[test]
    fn two_minutes_fold_into_the_sparklines_columns_keeping_each_peak() {
        let mut readings = vec![0.0; 40];
        readings[1] = 90.0;
        let cols = folded(&readings, 20);
        assert_eq!(cols.len(), 20);
        assert_eq!(cols[0], 90.0, "a spike in the older minute stays");
        assert_eq!(folded(&[1.0, 2.0, 3.0], 20), vec![1.0, 2.0, 3.0]);
        assert_eq!(folded(&[1.0, 5.0, 2.0], 2), vec![5.0, 2.0]);
    }

    #[test]
    fn the_menu_sorts_by_cpu_then_memory() {
        let item = |id: &str, cpu: f64, memory: u64| Item {
            id: id.into(),
            data: serde_json::json!({ "cpu": cpu, "memory": memory }),
            ..Item::default()
        };
        let mut items = vec![item("a", 1.0, 900), item("b", 50.0, 10)];
        Sort::Cpu.sort(&mut items);
        assert_eq!(items[0].id, "b");
        Sort::Cpu.next().sort(&mut items);
        assert_eq!(items[0].id, "a");
        assert_eq!(Sort::Memory.next(), Sort::Cpu);
    }
}

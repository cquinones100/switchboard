//! Autopilot's view as mission control asks for it (`MissionView`): the
//! items `view` lays out, there while autopilot is on or a client has it
//! in front; drawn as UX 2.0's board (its heading, a column per place an
//! item stands, each item a card with its meter of stages, the chosen one's
//! stages and plan beside or under it) where it fits, else as the list;
//! each card's menu keeps to its item, and the `m` menu holds what changes
//! autopilot as a whole.

use ratatui::style::{Modifier, Style};
use ratatui::text::Span;

use crate::items::{Item, ViewData};
use crate::mission::choices::{Choice, Ctx, Do, add_hand_offs, choice, handoff};
use crate::mission::mission_view::{Asking, Beside, Canvas, Hints, MissionView};
use crate::mission::render::{
    ACCENT, About, Image, Picture, Row, board_hits, bold, fg, more_lit, pane_beside, pane_under,
    ready_diagrams, side_width, with_description,
};
use crate::mission::views::{self, Group, View, ViewId};
use crate::mission::{Focus, HitBox, Mission, Spot};
use crate::mux::part::Ctx as _;
use crate::mux::server::{ClientId, Server};
use crate::repos::Way;
use crate::settings;
use crate::sidebar::render::Line;
use crate::sidebar::text;
use crate::ui::Theme;
use crate::ui::kit::{self, Mark, Tone};
use crate::views::markdown::Images;
use ratatui::style::Color;
use serde_json::Value;

use super::Act;

/// Autopilot's own view.
pub const ID: ViewId = ViewId::new("autopilot");

/// Its `m` menu's options: its settings, then what changes it as a whole.
const SETTINGS: &str = "settings";
const PAUSE: &str = "pause";
const RESUME: &str = "resume";
const ASK_BEFORE_LANDING: &str = "ask-before-landing";
const LAND_WITHOUT_ASKING: &str = "land-without-asking";
const ASK_ME: &str = "ask-me";
const HANDS_FREE: &str = "hands-free";
const UNSKIP: &str = "unskip";
const STOP: &str = "stop";

/// What its `m` menu and the tabs' call its settings.
pub const SETTINGS_LABEL: &str = "Autopilot's settings…";

pub struct AutopilotView;

impl MissionView for AutopilotView {
    fn id(&self) -> ViewId {
        ID
    }

    fn title(&self) -> &'static str {
        "Autopilot"
    }

    fn about(&self) -> &'static str {
        "the note autopilot works, a card for each item"
    }

    fn detail(&self) -> &'static str {
        "The note's tabs working and open against its slots and cap, today's spend, and a card for each item in the column where it stands. Settings' \"Autopilot\" (autopilot) and \"Autopilot view\" (view_autopilot)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "autopilot"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Work, 2)
    }

    /// Its items, with what is landing for its cards' landing stages.
    fn data(&self, s: &mut Server, asking: &Asking<'_>) -> Option<ViewData> {
        let landing = asking
            .landing(s)
            .map(|d| d.items.clone())
            .unwrap_or_default();
        let items = s
            .part::<super::Autopilot>()
            .view(s, asking.keeps(ID), &landing)?;
        Some(ViewData {
            items,
            at: Some(1),
            ..ViewData::default()
        })
    }

    fn nav(&self, view: &View) -> (usize, Tone) {
        let items = view.data.items.iter().filter(|i| !views::is_header(i));
        (items.count(), Tone::Dim)
    }

    /// It stays while a client has it in front, with the mode off.
    fn stays_while_shown(&self) -> bool {
        true
    }

    fn grouped(&self) -> bool {
        true
    }

    /// Its items by how far along they are.
    fn follows_chosen(&self, _m: &Mission) -> bool {
        true
    }

    fn side_by_side(&self, v: &View, m: &Mission) -> bool {
        pilot_board_shown(v, m.laid().0 as usize)
    }

    fn side_step(&self, m: &Mission, v: &View, by: isize) -> Option<isize> {
        pilot_board_shown(v, m.laid().0 as usize).then(|| pilot_side_step(m, &v.data.items, by))
    }

    /// The chosen card's plan, beside the board or under it.
    fn beside(&self) -> Option<Beside> {
        Some(Beside {
            at: PILOT_SIDE_AT,
            share: PILOT_SIDE_W,
            board_min: PILOT_BOARD_AT,
            board_at: PILOT_BOARD_AT,
            field: "plan",
            place: PLAN_PLACE,
        })
    }

    fn hints(&self, v: &View, m: &Mission) -> Hints {
        const MENU: &str = "view actions: its settings, pause";
        if pilot_board_shown(v, m.laid().0 as usize) {
            Hints {
                moves: &[("hl", "column"), ("jk", "move")],
                menu: MENU,
                rest: &[],
                ..Hints::default()
            }
        } else {
            Hints {
                menu: MENU,
                ..Hints::default()
            }
        }
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        if pilot_board_shown(v, c.cols) {
            *c.pictures = pilot_board(v, c.cols, c.rows, m, c.lines, c.hits, c.meters);
        } else {
            crate::mission::render::list(v, c.cols, c.rows, m, 0, c.lines, c.hits);
        }
    }

    /// Its heading opens its menu.
    fn enter(&self, s: &mut Server, client: ClientId, _m: &Mission, item: &Item) -> bool {
        if item.id != super::view::HEADING {
            return false;
        }
        s.autopilot_menu(client);
        true
    }

    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        let mut out = pilot_choices(item, ctx);
        add_hand_offs(&mut out, handoff("autopilot", item), ctx);
        out
    }

    /// A blocked card's after line: to the item it names.
    fn part_clicked(&self, s: &mut Server, client: ClientId, n: usize) {
        s.pilot_blocker(client, n);
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }

    /// Its settings, then what changes autopilot as a whole, kept off its
    /// cards' menus.
    fn view_acts(&self, s: &Server, _m: &Mission) -> Vec<(String, &'static str)> {
        let mut out = vec![(SETTINGS_LABEL.to_string(), SETTINGS)];
        let mut add = |label: &str, act| out.push((label.to_string(), act));
        let mode = &s.part::<super::Autopilot>().mode;
        if mode.on {
            if mode.paused {
                add(super::line::RESUME, RESUME);
            } else {
                add(super::line::PAUSE, PAUSE);
            }
            if mode.land_without_asking {
                add("Ask before landing", ASK_BEFORE_LANDING);
            } else {
                add("Land without asking", LAND_WITHOUT_ASKING);
            }
            if mode.hands_free {
                add("Ask me again: hands-free off", ASK_ME);
            } else if settings::is_on(settings::Key::AUTOPILOT_HANDSFREE) {
                add("Hands-free: decide for me", HANDS_FREE);
            }
            if mode.skipped_here().next().is_some() {
                add("Take the skipped items again", UNSKIP);
            }
            add("Stop working the note", STOP);
        }
        out
    }

    fn acts_in_the_app(&self, act: &str) -> bool {
        // Pausing it is an action of the protocol's own.
        !matches!(act, PAUSE | RESUME)
    }

    fn view_act(&self, s: &mut Server, client: ClientId, act: &str) {
        let act = match act {
            SETTINGS => return s.autopilot_menu(client),
            PAUSE => Act::Pause,
            RESUME => Act::Resume,
            ASK_BEFORE_LANDING => Act::AskBeforeLanding,
            LAND_WITHOUT_ASKING => Act::LandWithoutAsking,
            ASK_ME => Act::AskMe,
            HANDS_FREE => Act::HandsFree,
            UNSKIP => Act::Unskip(None),
            STOP => Act::Stop,
            _ => return,
        };
        s.mission_do(client, Do::Autopilot(act), "");
    }
}

/// How wide the main area must be for UX 2.0's Autopilot board (its six
/// columns 17 wide), narrower showing the plain list; and how wide for the
/// chosen card's pane beside it, under it on a narrower screen, and how
/// many columns that takes.
pub const PILOT_BOARD_AT: usize = 108;
pub const PILOT_SIDE_AT: usize = 200;
pub(crate) const PILOT_SIDE_W: usize = 44;
/// Where a diagram of a plan that can't be drawn beside the board is shown
/// properly (`Markdown::parse`).
const PLAN_PLACE: &str = "its plan note in Notes";

/// Whether the Autopilot view is drawn as its board on a main area `cols`
/// wide: the screen wide enough, the view loaded and set up,
/// and at least one item, else as the plain list. The drawing, the layout's
/// sections, the footer's keys and `h`/`l` all ask this, so none of them
/// treats the list as the board.
pub fn pilot_board_shown(v: &View, cols: usize) -> bool {
    v.id == ID
        && cols >= PILOT_BOARD_AT
        && v.loaded
        && v.data.setup.is_none()
        && !v.data.items.is_empty()
}

/// h and l on the Autopilot board: the next column with cards in it, at
/// the same row as far as it reaches. Its items aren't in their columns'
/// order alone (headings lead them and the skipped), so each column
/// is found by its items' group.
fn pilot_side_step(m: &Mission, items: &[crate::items::Item], by: isize) -> isize {
    let columns: Vec<Vec<usize>> = crate::autopilot::view::COLUMNS
        .iter()
        .map(|c| {
            (0..items.len())
                .filter(|&i| items[i].group.as_deref() == Some(*c))
                .collect()
        })
        .collect();
    let cursor = m.cursor.max(0) as usize;
    let Some((at, row)) = columns
        .iter()
        .enumerate()
        .find_map(|(c, held)| Some((c, held.iter().position(|&i| i == cursor)?)))
    else {
        return m.cursor;
    };
    let mut c = at as isize + by;
    while c >= 0 && (c as usize) < columns.len() {
        let held = &columns[c as usize];
        if let Some(&last) = held.last() {
            return held.get(row).copied().unwrap_or(last) as isize;
        }
        c += by;
    }
    m.cursor
}

impl Server {
    /// A click on the `n`th after line of the chosen blocked card: to the
    /// item it names, as that item's choice in the card's menu goes.
    pub(crate) fn pilot_blocker(&mut self, client: ClientId, n: usize) {
        let Some(item) = self
            .mission_mut(client)
            .and_then(|m| m.chosen_item().cloned())
        else {
            return;
        };
        let list = self.item_choices(&ID, &item, &[]);
        match blocker_act(&item, n, &list) {
            Some(c) => self.mission_do(client, c.act, &c.label),
            None => self.say(
                Some(client),
                "No tab is working that item and it has no plan to open.",
            ),
        }
    }
}

/// A card's meter's color: its column's tone, red once a stage failed.
fn pilot_tone(item: &Item) -> Tone {
    if item
        .data
        .pointer("/pilot/failed")
        .and_then(serde_json::Value::as_bool)
        == Some(true)
    {
        return Tone::Failed;
    }
    match item.group.as_deref() {
        Some("Working") => Tone::Working,
        Some("Waiting on you") => Tone::Needs,
        Some("Landing") => Tone::Landing,
        Some("Landed") => Tone::Done,
        _ => Tone::Faint,
    }
}

/// How long a card's item has worked, while it works ("worked 42m"), or
/// how long it took once landed ("took 1h12m"); none before it opened.
fn pilot_timer(pilot: &serde_json::Value, now_secs: i64) -> Option<String> {
    let started = pilot["started"].as_i64()?;
    Some(match pilot["ended"].as_i64() {
        Some(ended) => format!("took {}", crate::ui::when::span(ended - started)),
        None => format!("worked {}", crate::ui::when::span(now_secs - started)),
    })
}

/// UX 2.0's Autopilot view as a board (src/autopilot/view.rs): its heading
/// (`AUTO`, the note bold, its facts dim, the button that opens its menu,
/// and today's spend against its limit as a meter at the right), then the
/// kit's board (board 0c), a column per place an item stands, each item a
/// card (`pilot_card`), its meter of stages done placed as an image. On a
/// screen `PILOT_SIDE_AT` wide the chosen item sits beside it in full, with
/// its stages and its plan under them, and under the board on a narrower
/// one with the room, its five columns taking the width; the diagrams the
/// plan draws as pictures come back, for the frame to place.
#[allow(clippy::too_many_arguments)]
fn pilot_board(
    view: &View,
    cols: usize,
    rows: usize,
    m: &Mission,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
    meters: &mut Vec<Image>,
) -> Vec<Picture> {
    const SPEND_W: usize = 12;
    let theme = &m.snap.theme;
    let items = &view.data.items;
    let chosen = |i: usize| m.cursor >= 0 && i == m.cursor as usize;
    // Under the mouse: the card, or one of a blocked card's after lines.
    let lit = |i: usize| {
        !chosen(i)
            && matches!(m.hover, Some(Spot::Index(at) | Spot::Part(at, _)) if at == i as isize)
    };
    if let Some((at, head)) = items.iter().enumerate().find(|(_, i)| views::is_summary(i)) {
        let spend = head.data.get("spend").and_then(serde_json::Value::as_array);
        let spend_w = if spend.is_some() { SPEND_W + 2 } else { 0 };
        // Its menu's button, lit under the mouse or while Tab's focus is on
        // the heading, before the spend.
        let button_lit = m.hover == Some(Spot::Menu(at as isize))
            || (m.focus == Some(Focus::Item) && chosen(at));
        let button = kit::keycap("m", "☰ Menu", button_lit, m.snap.caps, theme);
        let button_w = text::spans_width(&button);
        let button_x = cols.saturating_sub(spend_w + button_w);
        hits.push(HitBox {
            y: lines.len() as u16,
            x0: button_x as u16,
            x1: (button_x + button_w).saturating_sub(1) as u16,
            spot: Spot::Menu(at as isize),
        });
        hits.push(HitBox {
            y: lines.len() as u16,
            x0: 0,
            x1: cols.saturating_sub(1) as u16,
            spot: Spot::Index(at as isize),
        });
        let mut row = Row::default();
        row.put(" AUTO ", bold(ACCENT))
            .put(head.title.clone(), bold(theme.bright))
            .put(format!("   {}", head.detail), fg(theme.dim));
        let fill = if chosen(at) {
            Some(theme.highlight)
        } else {
            lit(at).then_some(theme.panel)
        };
        let mut spans = row.fitted(cols.saturating_sub(spend_w + button_w), Style::new());
        spans.extend(button);
        if let Some(spend) = spend {
            let n = |i: usize| {
                spend
                    .get(i)
                    .and_then(serde_json::Value::as_f64)
                    .unwrap_or(0.0)
            };
            let frac = if n(1) > 0.0 {
                (n(0) / n(1)) as f32
            } else {
                0.0
            };
            let tone = if frac >= 1.0 {
                Tone::Failed
            } else if frac >= 0.8 {
                Tone::Needs
            } else {
                Tone::Done
            };
            meters.push(Image::meter(
                "autopilot/spend".into(),
                cols.saturating_sub(SPEND_W + 1),
                lines.len(),
                SPEND_W,
                frac,
                tone.fg(theme),
            ));
            spans.push(Span::raw(" ".repeat(spend_w)));
        }
        lines.push(Line { spans, fill });
        lines.push(Row::default().line(cols, None));
    }
    let body = rows.saturating_sub(1 + lines.len());
    let top = lines.len();
    let side_w = side_width(m, "autopilot", cols);
    let board_w = cols - side_w;
    let columns = crate::autopilot::view::board_columns(items);
    let held: Vec<Vec<usize>> = columns
        .iter()
        .map(|column| {
            (0..items.len())
                .filter(|&i| items[i].group.as_deref() == Some(*column))
                .collect()
        })
        .collect();
    let board_columns: Vec<kit::BoardColumn> = columns
        .iter()
        .zip(&held)
        .map(|(column, indices)| kit::BoardColumn {
            name: column.to_string(),
            tone: pilot_column_tone(column),
            cards: indices
                .iter()
                .map(|&i| pilot_card(&items[i], i, chosen(i), lit(i), m))
                .collect(),
        })
        .collect();
    let drawn = kit::board(&board_columns, board_w, body, more_lit(m), theme);
    // A blocked card's after lines, each a click of its own that goes to
    // the item it names, ahead of the card's own click.
    for p in &drawn.placed {
        let at = held[p.column][p.card];
        let blockers = items[at].data["after"]
            .as_array()
            .map_or(0, Vec::len)
            .min(PILOT_BLOCKERS_SHOWN);
        let title = &board_columns[p.column].cards[p.card].title;
        let first = 2 + kit::title_lines(title, p.w.saturating_sub(4)).len();
        for n in 0..blockers {
            let dy = first + n;
            if dy + 1 >= p.h {
                break;
            }
            hits.push(HitBox {
                y: (top + p.y + dy) as u16,
                x0: (p.x + 1) as u16,
                x1: (p.x + p.w).saturating_sub(2) as u16,
                spot: Spot::Part(at as isize, n),
            });
        }
    }
    board_hits(&drawn, top, hits, |c, i| held[c][i], 0);
    for p in &drawn.placed {
        let card = &board_columns[p.column].cards[p.card];
        let item = &items[held[p.column][p.card]];
        if let (Some(row), Some((frac, tone))) = (card.meter_row(p.w), card.meter) {
            meters.push(Image::meter(
                format!("autopilot/{}", item.id),
                p.x + 2,
                top + p.y + row,
                p.w.saturating_sub(4),
                frac,
                tone.fg(theme),
            ));
        }
    }
    let mut rows = drawn.lines;
    let about = usize::try_from(m.cursor).ok().and_then(|c| items.get(c));
    let under = side_w == 0 && about.is_some_and(|item| !views::is_summary(item));
    let about_w = if under { board_w } else { side_w };
    let about = about
        .filter(|_| about_w > 0)
        .map(|item| pilot_about(item, about_w, theme, ready_diagrams(m).as_ref()));
    let pictures = if under {
        pane_under(about, &mut rows, body, board_w, m, top, hits, theme)
    } else {
        pane_beside(about, &mut rows, body, board_w, side_w, m, top, hits, theme)
    };
    lines.extend(rows.into_iter().map(|spans| Line { spans, fill: None }));
    pictures
}

/// An Autopilot column's tone, as the kit marks where an item stands.
fn pilot_column_tone(column: &str) -> Tone {
    match column {
        "Working" => Tone::Working,
        "Waiting on you" => Tone::Needs,
        "Landing" => Tone::Landing,
        "Landed" => Tone::Done,
        "Skipped" => Tone::Faint,
        _ => Tone::Dim,
    }
}

/// How many of the items a blocked item waits on its card names, the rest
/// counted in a line under them.
const PILOT_BLOCKERS_SHOWN: usize = 3;

/// An Autopilot item's card: on its top edge its state's mark and its
/// tab's number (or its place in line, or "closed"), a red ✕ at the right
/// once a stage failed; its first line, where it is and how long it has
/// worked as its facts, and a meter of its stages done. A skipped item's
/// card says "skipped by you", and one held by a board's review says what
/// it waits on, both dim with no meter. A blocked one (board 113) is named
/// "blocked" with the idle mark, and under a dim "after" names each item it
/// waits on, a line each (`blocker_line`), `PILOT_BLOCKERS_SHOWN` at most
/// and then how many more. An issue's card names its priority first.
fn pilot_card(item: &Item, at: usize, chosen: bool, hovered: bool, m: &Mission) -> kit::BoardCard {
    let theme = &m.snap.theme;
    let pilot = item.data.get("pilot");
    let skipped = item.data.get("skipped").is_some();
    let held = item.data.get("waitsOn").is_some();
    let after = item.data["after"].as_array();
    // An item in line whose last start failed (`view::say_failed_starts`).
    let start_failed = item.data["startFailed"].as_str();
    let failed = pilot.and_then(|p| p["failed"].as_bool()) == Some(true) || start_failed.is_some();
    let stages = |p: &serde_json::Value| p["done"].as_f64().unwrap_or(0.0) as f32 / 8.0;
    let (name, where_, meter) = match pilot {
        // A skipped item has no place in line and no stages.
        None if skipped => (String::new(), "skipped by you".to_string(), None),
        // Nor has one blocked by open items, or held by a board's review.
        None if after.is_some() => ("blocked".to_string(), "after".to_string(), None),
        None if held => (String::new(), item.detail.clone(), None),
        Some(p) if p["closed"] == true => {
            ("closed".to_string(), item.detail.clone(), Some(stages(p)))
        }
        Some(p) => (
            format!("tab {}", p["index"]),
            item.detail
                .split_once(" · ")
                .map_or(item.detail.as_str(), |(_, w)| w)
                .to_string(),
            Some(stages(p)),
        ),
        None => {
            let place = item.data["place"].as_u64().unwrap_or(1);
            (
                crate::mission::landing_view::ordinal(place),
                match start_failed {
                    Some(why) => format!("start failed: {why}"),
                    None if place == 1 => "opens next".to_string(),
                    None => format!("{} in line", crate::mission::landing_view::ordinal(place)),
                },
                None,
            )
        }
    };
    let mark = if failed {
        None
    } else {
        match item.group.as_deref() {
            Some("Next up") => Some(Mark::Pending),
            Some("Blocked") => Some(Mark::Idle),
            Some("Working") => Some(Mark::Working),
            Some("Waiting on you") => Some(Mark::Needs),
            Some("Landing") => Some(Mark::Landing),
            Some("Landed") => Some(Mark::Passed),
            _ => None,
        }
    };
    let title = pilot
        .and_then(|p| p["item"].as_str())
        .or_else(|| item.data["next"].as_str())
        .unwrap_or(&item.title)
        .to_string();
    let mut facts = Vec::new();
    // An issue's priority (`view::say_priorities`), before what it waits on.
    if let Some(p) = item.data["priority"].as_u64() {
        facts.push(vec![Span::styled(format!("priority {p}"), fg(theme.dim))]);
    }
    facts.push(vec![Span::styled(
        where_,
        fg(if skipped { theme.faint } else { theme.dim }),
    )]);
    if let Some(words) = pilot.and_then(|p| pilot_timer(p, m.snap.now_secs)) {
        facts.push(vec![Span::styled(words, fg(theme.dim))]);
    }
    // A landing card names the way its repository lands by (board 194).
    if let Some(way) = pilot.and_then(|p| p["way"].as_str()).and_then(Way::parse) {
        facts.push(kit::way_chip(way.chip(), m.snap.caps, theme));
    }
    let blockers = after.map_or(&[][..], Vec::as_slice);
    for (n, on) in blockers.iter().take(PILOT_BLOCKERS_SHOWN).enumerate() {
        let lit = m.hover == Some(Spot::Part(at as isize, n));
        facts.push(blocker_line(on, lit, m.snap.frame, theme));
    }
    // The rest are counted, so a card stays short enough to be drawn; the
    // pane beside the board and the menu have every one.
    if let Some(more) = blockers.len().checked_sub(PILOT_BLOCKERS_SHOWN + 1) {
        facts.push(vec![Span::styled(
            format!("and {} more", more + 1),
            fg(theme.dim),
        )]);
    }
    let name_tone = if after.is_some() {
        Tone::Dim
    } else {
        Tone::Text
    };
    kit::BoardCard {
        mark: mark.map(|k| kit::mark(k, m.snap.frame, theme)),
        name: Span::styled(name, name_tone.bold(theme)),
        state: if failed {
            vec![kit::mark(Mark::Failed, 0, theme)]
        } else {
            Vec::new()
        },
        title,
        title_look: if skipped || (held && after.is_none()) {
            kit::Title::Past
        } else {
            kit::Title::Live
        },
        facts,
        meter: meter
            .filter(|_| !skipped)
            .map(|frac| (frac, pilot_tone(item))),
        chosen,
        hovered,
    }
}

/// One item a blocked item waits on (`view::blockers`), as a line of its
/// card and of the pane beside the board: the mark of where it stands
/// (its tab's column, idle when it is blocked itself, pending while it
/// waits in line or the queue won't take it), its tab's number
/// when one works it, and its first line, dim, underlined under the mouse.
fn blocker_line(
    on: &serde_json::Value,
    lit: bool,
    frame: usize,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let mark = match on["column"].as_str() {
        Some("Blocked") => Mark::Idle,
        Some("Working") => Mark::Working,
        Some("Waiting on you") => Mark::Needs,
        Some("Landing") => Mark::Landing,
        Some("Landed") => Mark::Passed,
        _ => Mark::Pending,
    };
    let mut line = vec![kit::mark(mark, frame, theme), Span::raw(" ")];
    if let Some(index) = on["index"].as_u64() {
        line.push(Span::styled(format!("{index} "), bold(theme.bright)));
    }
    let words = fg(if lit { theme.bright } else { theme.dim });
    line.push(Span::styled(
        on["item"].as_str().unwrap_or_default().to_string(),
        if lit {
            words.add_modifier(Modifier::UNDERLINED)
        } else {
            words
        },
    ));
    line
}

/// Where an item a blocked item waits on stands, in words, for the pane.
fn blocker_stands(on: &serde_json::Value) -> String {
    match (
        on["index"].as_u64(),
        on["column"].as_str(),
        on["place"].as_u64(),
    ) {
        (Some(index), Some(column), _) => format!("tab {index}, {}", column.to_lowercase()),
        (_, Some(_), _) => "blocked itself".to_string(),
        (_, None, Some(place)) => format!(
            "{} in line, no tab yet",
            crate::mission::landing_view::ordinal(place)
        ),
        (_, None, None) => "open, not in line".to_string(),
    }
}

/// The chosen item beside the board: its first line in full, bold and
/// wrapped, where it stands dim, a rule, then a tab's eight stages, each
/// its name and its words in its stage's color; under them, for a card, a
/// rule and its plan, as a ticket's description sits beside the Tickets
/// board: the plan note's name dim, then its Markdown, whole, for the
/// board to show the part that fits. A card whose item links no plan says so, faint, and so does one
/// whose plan note isn't there, and a tab left from a note worked before,
/// whose plans aren't read.
fn pilot_about(item: &Item, side_w: usize, theme: &Theme, images: Option<&Images>) -> About {
    let inner = side_w.saturating_sub(3);
    let name = item
        .data
        .pointer("/pilot/item")
        .and_then(serde_json::Value::as_str)
        .or_else(|| item.data["next"].as_str())
        .unwrap_or(&item.title);
    let mut out: Vec<Vec<Span<'static>>> = text::wrap(name, inner)
        .into_iter()
        .map(|l| vec![Span::styled(l, bold(theme.bright))])
        .collect();
    let after = item.data["after"].as_array();
    let detail = match item.data["place"].as_u64() {
        None if after.is_some_and(|a| a.len() == 1) => {
            "Blocked: opens once the item it waits on is ticked".to_string()
        }
        None if after.is_some() => {
            "Blocked: opens once every item it waits on is ticked".to_string()
        }
        None if item.data.get("waitsOn").is_some() => format!(
            "Waits on {}, still open: opens once it is ticked",
            item.data["waitsOn"].as_str().unwrap_or_default()
        ),
        Some(1) => "Opens next".to_string(),
        Some(n) => format!("Opens {} in line", crate::mission::landing_view::ordinal(n)),
        None => item.detail.clone(),
    };
    let detail = match item.data["startFailed"].as_str() {
        Some(why) => format!("{detail}, its last start failed: {why}"),
        None => detail,
    };
    for l in text::wrap(&detail, inner) {
        out.push(vec![Span::styled(l, fg(theme.dim))]);
    }
    // What a blocked item waits on: each item whole, wrapped under its
    // mark and tab's number, then where it stands on a line of its own.
    if let Some(after) = after {
        out.push(Vec::new());
        out.push(kit::label("After", Tone::Dim, None, inner, theme));
        for on in after {
            let mut lead = blocker_line(on, false, 0, theme);
            lead.pop();
            let indent = text::spans_width(&lead);
            let name = on["item"].as_str().unwrap_or_default();
            for (n, l) in text::wrap(name, inner.saturating_sub(indent).max(1))
                .into_iter()
                .enumerate()
            {
                let mut line = if n == 0 {
                    lead.clone()
                } else {
                    vec![Span::raw(" ".repeat(indent))]
                };
                line.push(Span::styled(l, fg(theme.text)));
                out.push(line);
            }
            for l in text::wrap(&blocker_stands(on), inner.saturating_sub(indent).max(1)) {
                out.push(vec![
                    Span::raw(" ".repeat(indent)),
                    Span::styled(l, fg(theme.dim)),
                ]);
            }
        }
    }
    let stages = item
        .data
        .pointer("/pilot/stages")
        .and_then(serde_json::Value::as_array);
    if stages.is_some() {
        out.push(vec![kit::rule(inner, theme)]);
    }
    for (name, cell) in crate::autopilot::view::STAGES
        .iter()
        .zip(stages.into_iter().flatten())
    {
        let look = cell
            .get(0)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        let words = cell
            .get(1)
            .and_then(serde_json::Value::as_str)
            .unwrap_or("");
        out.push(vec![
            Span::styled(text::pad(name, 12), fg(theme.dim)),
            Span::styled(
                words.to_string(),
                crate::mission::landing_view::Stage::named(look)
                    .tone()
                    .style(theme),
            ),
        ]);
    }
    let is_a_card = item.group.is_some();
    if !is_a_card {
        return About {
            lines: out,
            pictures: Vec::new(),
        };
    }
    out.push(vec![kit::rule(inner, theme)]);
    let plan_name = item.data["planName"].as_str();
    let said = |words: String, tone: Color, out: &mut Vec<Vec<Span<'static>>>| {
        for l in text::wrap(&words, inner) {
            out.push(vec![Span::styled(l, fg(tone))]);
        }
    };
    match (plan_name, item.data["plan"].as_str()) {
        (Some(name), Some(plan)) if !plan.trim().is_empty() => {
            said(name.to_string(), theme.dim, &mut out);
            out.push(Vec::new());
            with_description(out, plan, PLAN_PLACE, inner, theme, images)
        }
        (name, plan) => {
            let words = match (name, plan) {
                (Some(name), None) => format!("Plan not found: {name}"),
                (Some(name), Some(_)) => format!("Nothing in {name} yet"),
                (None, _) if item.data["planElsewhere"] == true => {
                    "Its plan is with another note".to_string()
                }
                (None, _) => "No plan".to_string(),
            };
            said(words, theme.faint, &mut out);
            About {
                lines: out,
                pictures: Vec::new(),
            }
        }
    }
}

/// A blocked card's way to an item it waits on (`view::blockers`): the
/// tab working it while one of autopilot's is open on it, else its plan
/// note; nothing when it has neither.
fn blocker_choice(on: &Value, ctx: &Ctx<'_>) -> Option<Choice> {
    let item = on["item"].as_str().unwrap_or_default();
    let tab = on["tab"]
        .as_str()
        .and_then(|t| ctx.tabs.iter().find(|m| m.id.to_string() == t));
    if let Some(t) = tab {
        return Some(choice(
            'b',
            format!("Go to tab {}: {item}", t.index),
            Do::GoTo(t.id),
        ));
    }
    let plan = on["plan"].as_str().filter(|p| !p.is_empty())?;
    Some(choice(
        'b',
        format!("Open the plan of: {item}"),
        Do::OpenNote(plan.to_string()),
    ))
}

/// What a click on the `n`th after line of a blocked card does: the act of
/// its choice in the card's menu (`list`, `pilot_choices`), found by where
/// it leads, since an item with no tab and no plan has no choice: its tab
/// while the menu goes there, else its plan, as the menu falls back to it
/// once the tab has closed.
pub(crate) fn blocker_act(item: &Item, n: usize, list: &[Choice]) -> Option<Choice> {
    let on = item.data["after"].get(n)?;
    let tab = on["tab"].as_str();
    let plan = on["plan"].as_str();
    let to_tab = list
        .iter()
        .find(|c| matches!(&c.act, Do::GoTo(t) if tab == Some(t.to_string().as_str())));
    let to_plan = list
        .iter()
        .find(|c| matches!(&c.act, Do::OpenNote(p) if plan == Some(p.as_str())));
    to_tab.or(to_plan).cloned()
}

/// A card's menu in Autopilot's view (src/autopilot/view.rs): for a
/// blocked one (boards 113 and 114), first a choice per item it waits on
/// (`blocker_choice`) and its own plan in Notes; then its tab, its
/// item skipped (an item to open next too) or a skipped one taken again;
/// for an issue in line or blocked, "Put next", "Move up" and "Move down",
/// which change its priority label (`view::say_priorities`).
/// What changes the whole mode is on the view's own menu (`m`,
/// `Server::view_menu`), not on every card.
fn pilot_choices(item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
    use crate::autopilot::Act;
    let mut out = Vec::new();
    if let Some(after) = item.data["after"].as_array() {
        out.extend(after.iter().filter_map(|on| blocker_choice(on, ctx)));
        if let Some(file) = item.data["planFile"].as_str() {
            out.push(choice(
                'p',
                "Open its plan in Notes",
                Do::OpenNote(file.to_string()),
            ));
        }
    }
    let tab = item
        .data
        .pointer("/pilot/tab")
        .and_then(Value::as_str)
        // A landing whose tab is closed names a tab id another may have since.
        .filter(|_| item.data.pointer("/pilot/closed") != Some(&Value::Bool(true)))
        .and_then(|t| ctx.tabs.iter().find(|m| m.id.to_string() == t));
    if let Some(t) = tab {
        out.push(choice(
            'g',
            format!("Go to tab {}", t.index),
            Do::GoTo(t.id),
        ));
    }
    // A landed item has nothing left to skip.
    let landed = item.data.pointer("/pilot/left") == Some(&Value::Bool(true));
    let skip = item
        .data
        .pointer("/pilot/item")
        .filter(|_| !landed)
        .or_else(|| item.data.get("next"))
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty());
    if let Some(text) = skip {
        out.push(choice(
            's',
            format!("Skip its item: {text}"),
            Do::Autopilot(Act::Skip(text.to_string())),
        ));
    }
    if let Some(text) = item.data.get("skipped").and_then(Value::as_str) {
        out.push(choice(
            't',
            "Take this item again",
            Do::Autopilot(Act::Unskip(Some(text.to_string()))),
        ));
    }
    if let (Some(text), Some(p)) = (
        item.data["next"].as_str(),
        item.data["priority"].as_u64().map(|p| p as u8),
    ) {
        use crate::autopilot::issues::{HIGHEST, LOWEST};
        let to = |n: u8| Do::Autopilot(Act::Priority(text.to_string(), n));
        // At the highest too, since another issue there may come first.
        out.push(choice(
            'n',
            format!("Put next (priority {HIGHEST})"),
            to(HIGHEST),
        ));
        // One below the highest moves up by "Put next".
        if p > HIGHEST + 1 {
            out.push(choice(
                'u',
                format!("Move up (priority {})", p - 1),
                to(p - 1),
            ));
        }
        if p < LOWEST {
            out.push(choice(
                'd',
                format!("Move down (priority {})", p + 1),
                to(p + 1),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::render::tests::{
        list_view, long_description, mission, pilot_row, pilot_summary, texts,
    };
    use crate::mission::render::{description_beside, drawn};
    use crate::sidebar::TabState;

    #[test]
    fn autopilot_keeps_the_chosen_card_in_sight() {
        let rows: Vec<_> = (1..=10)
            .map(|n| pilot_row(n, &format!("item-{n}"), TabState::Working))
            .collect();
        let list = crate::autopilot::view::items(
            &pilot_summary(),
            "",
            "",
            &rows,
            &[],
            &[],
            &[],
            &std::collections::HashMap::new(),
        );
        let last = list
            .iter()
            .position(|i| i.title.contains("item-10"))
            .unwrap();
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::autopilot::mission_view::ID,
                "Autopilot",
                list,
            )],
        );
        m.view = 1;
        m.cursor = last as isize;
        let (lines, hits, meters, _) = drawn(&m, 125, 24);
        let text = texts(&lines);
        assert!(
            text[..23].iter().any(|l| l.contains("item-10")),
            "the chosen card in sight: {text:#?}"
        );
        assert!(hits.iter().any(|h| h.spot == Spot::Index(last as isize)));
        assert!(meters.iter().all(|meter| (meter.y as usize) < 23));
    }

    #[test]
    fn autopilot_times_each_card_until_it_lands() {
        let now = 1_700_100_000;
        let mut working = pilot_row(3, "Give notes stable IDs", TabState::Working);
        working.started = Some(now - 42 * 60);
        let mut landed = pilot_row(4, "Port the PR board", TabState::Idle);
        landed.left = true;
        landed.started = Some(now - 86_000);
        landed.ended = Some(now - 86_000 + 72 * 60);
        let list = crate::autopilot::view::items(
            &pilot_summary(),
            "",
            "",
            &[working, landed],
            &[],
            &[],
            &[],
            &std::collections::HashMap::new(),
        );
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::autopilot::mission_view::ID,
                "Autopilot",
                list,
            )],
        );
        m.snap.now_secs = now;
        m.view = 1;
        let (lines, _, _, _) = drawn(&m, 300, 24);
        let text = texts(&lines).join("\n");
        assert!(
            text.contains("tab 3 ─") && text.contains("worked 42m"),
            "{text}"
        );
        assert!(
            text.contains("tab 4 ─") && text.contains("took 1h12m"),
            "{text}"
        );
        // A narrow card keeps its tab's number and shows the time alone.
        let (lines, _, _, _) = drawn(&m, 160, 24);
        let text = texts(&lines).join("\n");
        assert!(text.contains("tab 3 ─") && text.contains(" 42m "), "{text}");
        assert!(
            text.contains("tab 4 ─") && text.contains(" 1h12m "),
            "{text}"
        );
    }

    #[test]
    fn an_item_whose_start_failed_says_why_on_its_card_and_beside_the_board() {
        let mut list = crate::autopilot::view::items(
            &pilot_summary(),
            "",
            "",
            &[],
            &["Offline item".into(), "Later".into()],
            &[],
            &[],
            &std::collections::HashMap::new(),
        );
        let failed = std::collections::HashMap::from([(
            "Offline item".to_string(),
            "couldn't fetch origin's main".to_string(),
        )]);
        crate::autopilot::view::say_failed_starts(&mut list, &failed);
        let chosen = list
            .iter()
            .position(|i| i.id == "next:Offline item")
            .unwrap();
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::autopilot::mission_view::ID,
                "Autopilot",
                list,
            )],
        );
        m.view = 1;
        m.cursor = chosen as isize;
        let text = texts(&drawn(&m, 200, 30).0).join("\n");
        assert!(text.contains("start failed: couldn't"), "{text}");
        assert!(
            text.contains("2nd in line"),
            "the other card as before: {text}"
        );
        assert!(
            text.contains("its last start failed"),
            "beside the board: {text}"
        );
    }

    #[test]
    fn autopilot_names_its_repository_s_way_in_its_heading_and_on_a_landing_card() {
        let mut landing = pilot_row(3, "Give notes stable IDs", TabState::Working);
        landing.loop_skill = Some("queue".into());
        landing.phase = Some("pushing".into());
        landing.landing = Some(serde_json::json!({ "holding": true, "phase": "pushing" }));
        let summary = crate::autopilot::Summary {
            way: Some(Way::SwitchboardQueue),
            ..pilot_summary()
        };
        let list = crate::autopilot::view::items(
            &summary,
            "",
            "",
            &[
                landing,
                pilot_row(4, "Port the PR board", TabState::Working),
            ],
            &[],
            &[],
            &[],
            &std::collections::HashMap::new(),
        );
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::autopilot::mission_view::ID,
                "Autopilot",
                list,
            )],
        );
        m.view = 1;
        let text = texts(&drawn(&m, 200, 30).0);
        assert!(
            text.iter()
                .any(|l| l.contains("lands by Switchboard's merge queue · without asking")),
            "{text:#?}"
        );
        // The landing card's chip, and none on the working one's.
        assert_eq!(
            text.iter()
                .filter(|l| l.contains("Switchboard's queue"))
                .count(),
            1,
            "{text:#?}"
        );
    }

    #[test]
    fn autopilot_is_a_board_of_its_items_with_the_skipped_last() {
        let mut landing = pilot_row(3, "Give notes stable IDs", TabState::Working);
        landing.loop_skill = Some("queue".into());
        landing.phase = Some("pushing".into());
        landing.landing = Some(serde_json::json!({ "holding": true, "phase": "pushing" }));
        let rows = vec![
            landing,
            pilot_row(4, "Port the PR board", TabState::Waiting),
        ];
        let list = crate::autopilot::view::items(
            &pilot_summary(),
            "",
            "",
            &rows,
            &["Third".into(), "Fourth".into()],
            &[],
            &["Old idea".into()],
            &std::collections::HashMap::from([
                (
                    "Give notes stable IDs".to_string(),
                    crate::tickets::notes::PlanNote {
                        name: "Plan - Stable IDs".into(),
                        text: Some(
                            "## Today\n\nNotes are found by name.\n\n## Steps\n\n1. Give each a line of its own."
                                .into(),
                        ),
                    file: None,
                    },
                ),
                (
                    "Third".to_string(),
                    crate::tickets::notes::PlanNote {
                        name: "Plan - Third".into(),
                        text: None,
                    file: None,
                    },
                ),
            ]),
        );
        let at_title = |title: &str| list.iter().position(|i| i.title == title).unwrap();
        let chosen = at_title("Give notes stable IDs");
        let (no_plan, plan_missing) = (at_title("Port the PR board"), at_title("1. Third"));
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::autopilot::mission_view::ID,
                "Autopilot",
                list,
            )],
        );
        m.view = 1;
        m.size = (200, 30);
        // A card whose item links no plan says so, and so does one whose
        // plan note isn't there; the heading says nothing of a plan.
        let beside = |m: &mut Mission, cursor: usize| {
            m.cursor = cursor as isize;
            texts(&drawn(m, 200, 30).0).join("\n")
        };
        let pane = beside(&mut m, no_plan);
        assert!(pane.contains("No plan"), "{pane}");
        assert!(description_beside(&m).is_none());
        let pane = beside(&mut m, plan_missing);
        assert!(pane.contains("Plan not found: Plan - Third"), "{pane}");
        let pane = beside(&mut m, 0);
        assert!(!pane.contains("No plan"), "{pane}");
        m.cursor = chosen as isize;
        let (lines, _, meters, _) = drawn(&m, 200, 30);
        let text = texts(&lines);
        // The chosen card's plan under its stages: the plan note's name,
        // then its Markdown, which is the text its diagrams are asked for.
        let line_of = |s: &str| {
            text.iter()
                .position(|l| l.contains(s))
                .unwrap_or_else(|| panic!("{s} in {text:#?}"))
        };
        assert!(line_of("closed") < line_of("Plan - Stable IDs"));
        assert!(line_of("Plan - Stable IDs") < line_of("Today"));
        assert!(line_of("Today") < line_of("Notes are found by name."));
        assert!(line_of("Notes are found by name.") < line_of("Give each a line of its own."));
        let (plan, _) = description_beside(&m).expect("the plan beside the board");
        assert!(plan.starts_with("## Today"), "{plan}");
        m.size = (100, 30);
        assert!(description_beside(&m).is_none(), "too narrow for the board");
        m.size = (200, 30);
        let at = text
            .iter()
            .position(|l| l.contains("AUTO Switchboard"))
            .unwrap();
        assert!(
            text[at].contains("1 of 2 working · 2 of 5 open · lands without asking")
                && text[at].contains("$5.00 of $20 today"),
            "{}",
            text[at]
        );
        let heads = &text[at + 2];
        for column in crate::autopilot::view::board_columns(&m.snap.views[0].data.items) {
            assert!(heads.contains(&column.to_uppercase()), "{heads}");
        }
        assert!(!heads.contains("BLOCKED"), "nothing is blocked: {heads}");
        assert!(
            heads.contains("NEXT UP 2") && heads.contains("LANDED 0"),
            "{heads}"
        );
        let board = text.join("\n");
        assert!(
            board.contains("tab 3") && board.contains("tab 4"),
            "{board}"
        );
        assert!(
            board.contains("opens next") && board.contains("2nd in line"),
            "{board}"
        );
        // The chosen card's stages beside the board.
        assert!(
            board.contains("✓ held") && board.contains("pushing…"),
            "{board}"
        );
        // The skipped item a card in the last column, with no band under
        // the board.
        assert!(heads.contains("SKIPPED 1"), "{heads}");
        let col = |l: &str, s: &str| l[..l.find(s).unwrap()].chars().count();
        let skipped_at = col(heads, "SKIPPED 1");
        let card = text.iter().position(|l| l.contains("Old idea")).unwrap();
        assert!(col(&text[card], "Old idea") >= skipped_at, "{}", text[card]);
        assert!(
            text[card..card + 3]
                .iter()
                .any(|l| l.contains("skipped by you")),
            "{board}"
        );
        assert_eq!(
            text.iter().filter(|l| l.contains("SKIPPED")).count(),
            1,
            "{board}"
        );
        // A meter for each card with stages, the landing one 6 of 8 done,
        // as its last line, and one for the spend: a quarter of the limit.
        let held = meters
            .iter()
            .find(|meter| meter.name == "autopilot/pilot:@3")
            .unwrap();
        assert_eq!(held.frac(), Some(6.0 / 8.0));
        let card = text.iter().position(|l| l.contains("▲ tab 3")).unwrap();
        let bottom = (card..text.len())
            .find(|&y| text[y].chars().nth(held.x as usize - 2) == Some('╰'))
            .unwrap();
        assert_eq!(held.y as usize, bottom - 1, "{text:#?}");
        let spend = meters
            .iter()
            .find(|meter| meter.name == "autopilot/spend")
            .unwrap();
        assert_eq!((spend.frac(), spend.y as usize), (Some(0.25), at));
        assert_eq!(meters.len(), 3);
        // At 160 columns the chosen card's pane is under the board, the
        // six columns taking the width.
        let (lines, _, _, _) = drawn(&m, 160, 40);
        let text = texts(&lines);
        let heads = text.iter().position(|l| l.contains("NEXT UP 2")).unwrap();
        assert!(!text[heads].contains('│'), "{}", text[heads]);
        let rule = (heads..text.len())
            .find(|&y| text[y].starts_with("────"))
            .unwrap_or_else(|| panic!("{text:#?}"));
        assert!(
            text[rule + 1].contains("Give notes stable IDs"),
            "{text:#?}"
        );
    }

    #[test]
    fn autopilot_has_no_skipped_column_while_nothing_is_skipped() {
        let rows = vec![pilot_row(3, "Give notes stable IDs", TabState::Working)];
        let list = crate::autopilot::view::items(
            &pilot_summary(),
            "",
            "",
            &rows,
            &["Third".into()],
            &[],
            &[],
            &std::collections::HashMap::new(),
        );
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::autopilot::mission_view::ID,
                "Autopilot",
                list,
            )],
        );
        m.view = 1;
        m.size = (200, 30);
        let text = texts(&drawn(&m, 200, 30).0);
        let heads = text
            .iter()
            .find(|l| l.contains("NEXT UP 1"))
            .unwrap_or_else(|| panic!("{text:#?}"));
        for column in ["Next up", "Working", "Waiting on you", "Landing", "Landed"] {
            assert!(heads.contains(&column.to_uppercase()), "{heads}");
        }
        assert!(!text.iter().any(|l| l.contains("SKIPPED")), "{text:#?}");
        assert!(!text.iter().any(|l| l.contains("BLOCKED")), "{text:#?}");
    }

    #[test]
    fn a_blocked_item_stands_in_its_own_column_naming_each_item_it_waits_on() {
        let rows = vec![pilot_row(3, "The base", TabState::Working)];
        let held = [crate::autopilot::pilot::Held {
            text: "Builds on both".into(),
            waits_on: "The base".into(),
            after: vec![
                ("The base".into(), crate::autopilot::pilot::Stands::Open),
                ("Third".into(), crate::autopilot::pilot::Stands::Queued(1)),
            ],
        }];
        let list = crate::autopilot::view::items(
            &pilot_summary(),
            "",
            "",
            &rows,
            &["Third".into()],
            &held,
            &[],
            &std::collections::HashMap::new(),
        );
        let blocked = list
            .iter()
            .position(|i| i.id == "held:Builds on both")
            .unwrap();
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::autopilot::mission_view::ID,
                "Autopilot",
                list,
            )],
        );
        m.view = 1;
        m.size = (200, 40);
        m.cursor = blocked as isize;
        let (lines, hits, _, _) = drawn(&m, 200, 40);
        let text = texts(&lines);
        let heads = text
            .iter()
            .find(|l| l.contains("NEXT UP 1"))
            .unwrap_or_else(|| panic!("{text:#?}"));
        let col = |l: &str, s: &str| {
            l[..l.find(s).unwrap_or_else(|| panic!("{s} in {l}"))]
                .chars()
                .count()
        };
        // Between Next up and Working.
        assert!(col(heads, "NEXT UP") < col(heads, "BLOCKED 1"), "{heads}");
        assert!(col(heads, "BLOCKED 1") < col(heads, "WORKING"), "{heads}");
        // Its card: named blocked, its item, a dim "after", then a line for
        // each item it waits on: the tab working one, the other in line.
        let row_of = |s: &str| {
            text.iter()
                .position(|l| l.contains(s))
                .unwrap_or_else(|| panic!("{s} in {text:#?}"))
        };
        let top = row_of("blocked  ");
        let under = col(heads, "BLOCKED 1");
        assert!(col(&text[top], "blocked  ") >= under, "{}", text[top]);
        assert!(
            text[top + 1].contains("Builds on both"),
            "{}",
            text[top + 1]
        );
        assert!(text[top + 2].contains("after"), "{}", text[top + 2]);
        assert!(text[top + 3].contains("3 The base"), "{}", text[top + 3]);
        assert!(text[top + 4].contains("◌ Third"), "{}", text[top + 4]);
        // Each of those lines is a click of its own, ahead of its card's.
        for (n, dy) in [(0, 3), (1, 4)] {
            let spot = Spot::Part(blocked as isize, n);
            let hit = hits
                .iter()
                .find(|h| h.y as usize == top + dy && h.x0 as usize >= under)
                .unwrap_or_else(|| panic!("a click on line {dy}"));
            assert_eq!(hit.spot, spot, "the after line before the card");
        }
        // Under the mouse, the line is underlined and its card lit.
        m.hover = Some(Spot::Part(blocked as isize, 1));
        let (lines, _, _, _) = drawn(&m, 200, 40);
        let lit = lines[top + 4]
            .spans
            .iter()
            .find(|s| s.content.contains("Third"))
            .unwrap();
        assert!(lit.style.add_modifier.contains(Modifier::UNDERLINED));
        // A card names three of them at most, then counts the rest, which
        // take no click.
        let item = &mut m.snap.views[0].data.items[blocked];
        item.data["after"] = serde_json::json!(
            (1..=6)
                .map(|n| serde_json::json!({ "item": format!("Dep {n}") }))
                .collect::<Vec<_>>()
        );
        m.hover = None;
        let (lines, hits, _, _) = drawn(&m, 200, 40);
        let card = texts(&lines);
        assert!(card[top + 5].contains("◌ Dep 3"), "{}", card[top + 5]);
        assert!(card[top + 6].contains("and 3 more"), "{}", card[top + 6]);
        assert!(card[top + 7].contains("╰"), "{}", card[top + 7]);
        assert!(
            !hits
                .iter()
                .any(|h| matches!(h.spot, Spot::Part(_, n) if n >= 3)),
            "only the lines shown take a click"
        );
        // The pane beside it says where each one stands.
        let board = text.join("\n");
        assert!(
            board.contains("Blocked: opens once every item it waits on is ticked"),
            "{board}"
        );
        assert!(board.contains("AFTER"), "{board}");
        // Each item it waits on whole, where it stands on the line under.
        let stands = |name: &str, words: &str| {
            assert!(
                text.windows(2)
                    .any(|w| w[0].contains(name) && w[1].contains(words)),
                "{name}, then {words}: {board}"
            );
        };
        stands("3 The base", "tab 3, working");
        stands("◌ Third", "1st in line, no tab yet");
        let blocked_itself = serde_json::json!({ "item": "Middle", "column": "Blocked" });
        assert_eq!(blocker_stands(&blocked_itself), "blocked itself");
        assert_eq!(
            blocker_line(&blocked_itself, false, 0, &m.snap.theme)[0].content,
            kit::mark(Mark::Idle, 0, &m.snap.theme).content
        );
    }

    #[test]
    fn the_autopilot_plan_beside_the_board_scrolls_too() {
        let rows = vec![pilot_row(3, "Give notes stable IDs", TabState::Working)];
        let list = crate::autopilot::view::items(
            &pilot_summary(),
            "",
            "",
            &rows,
            &[],
            &[],
            &[],
            &std::collections::HashMap::from([(
                "Give notes stable IDs".to_string(),
                crate::tickets::notes::PlanNote {
                    name: "Plan - Stable IDs".into(),
                    text: Some(long_description(40)),
                    file: None,
                },
            )]),
        );
        let chosen = list
            .iter()
            .position(|i| i.title == "Give notes stable IDs")
            .unwrap();
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::autopilot::mission_view::ID,
                "Autopilot",
                list,
            )],
        );
        m.view = 1;
        m.size = (160, 30);
        m.cursor = chosen as isize;
        let (lines, hits, _, _) = drawn(&m, 160, 30);
        assert!(!texts(&lines).join("\n").contains("Line 40"));
        m.hits = hits;
        let last = m.side_last().expect("the pane is shown");
        m.scroll_side(1000, last);
        let end = texts(&drawn(&m, 160, 30).0).join("\n");
        assert!(end.contains("Line 40"), "{end}");
        assert!(!end.contains("Plan - Stable IDs"), "{end}");

        // Another card's pane shows from its top, and so does this one
        // once chosen again after it was drawn.
        m.cursor = 0;
        assert_eq!(m.side_top(), 0);
        m.forget_side_elsewhere();
        m.cursor = chosen as isize;
        assert_eq!(m.side_top(), 0);
    }
}

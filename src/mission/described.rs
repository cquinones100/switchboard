//! Mission control as data, for the window a native client shows it in
//! (src/mux/native/boxes.rs): its list of views, and the view in front as
//! sections or columns of cards and rows with the chosen item's pane beside
//! them (boards 238 and 239 of the design). The server goes on composing,
//! ordering and moving through it; this says what each part holds, in the
//! colors its cells have, and the client lays it out.
//!
//! Every view is described the one way, from its items (`Item`), as
//! `render::list` draws one with no drawing of its own: under their headings
//! or groups, a table's cells under its columns. The Tabs view's cards and
//! the PR and ticket boards' say what theirs do. A pane beside that is a
//! description is its Markdown; any other (a Slack thread, an event) is the
//! text its view drew, read from the cells of `drawn`, which mission control
//! is drawn into for its hit boxes anyway: they are what paging, the panes
//! and the pane beside's scroll go by.

use ratatui::buffer::Buffer;
use ratatui::style::{Modifier, Style};
use ratatui::text::Span;
use serde::{Deserialize, Serialize};

use super::views::{self, View};
use super::{Focus, HitBox, Pane, Spot};
use super::{board_view, ci_view, history, keymap, mission_view, nav, render, tab_card, tabs_view};
use crate::items::Item;
use crate::mux::native::wire::Color;
use crate::sidebar::model;
use crate::ui::kit::{self, Mark, Tone};
use crate::views::markdown::Wanted;
use switchboard_ui::describe::{MOST_ROWS, Typed};

/// Mission control as a native client's window shows it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Mission {
    /// The list of views, and what is typed in its filter.
    pub groups: Vec<Group>,
    pub nav_filter: Option<Typed>,
    /// The part with the keys.
    pub keys: Keys,
    /// The view in front, and what its header says of it.
    pub title: String,
    pub subtitle: Vec<Words>,
    /// What filters it, whether or not it is being typed, and whether it
    /// takes one.
    pub filter: Option<Typed>,
    pub filters: bool,
    /// A view's name being typed after `v`.
    pub naming: Option<String>,
    /// What the last action did.
    pub note: Option<String>,
    /// The view in front, or the views shown at once.
    pub views: Vec<Shown>,
}

/// The part of the window that has the keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Keys {
    Views,
    ViewsFilter,
    Filter,
    #[default]
    List,
    Beside,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Group {
    pub name: String,
    pub views: Vec<Named>,
}

/// A view in the list of views: its place, and what the list says of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Named {
    pub place: usize,
    pub title: String,
    pub count: Option<Words>,
}

/// Words that look alike.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Words {
    pub text: String,
    pub fg: Color,
    pub bold: bool,
    /// Drawn as a chip.
    pub chip: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shown {
    /// Its place in the list of views, and among several shown at once.
    pub place: usize,
    pub cell: usize,
    pub title: String,
    pub front: bool,
    /// What stands over its items or in place of them: how to set it up, why
    /// its last look failed, that it is loading or has nothing.
    pub says: Vec<Words>,
    /// Whether its words are Switchboard's own (the keys', the settings'), so
    /// a key they name is shown as it is pressed.
    pub own: bool,
    /// Whether its sections stand side by side, a board's columns.
    pub board: bool,
    /// How many cards go side by side in a section of them, which `j` and
    /// `k` go by.
    pub across: usize,
    /// A table's columns and totals.
    pub columns: Vec<Column>,
    pub totals: Vec<String>,
    pub sections: Vec<Section>,
    /// The chosen item's `at`.
    pub chosen: i64,
    pub beside: Option<Beside>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub heading: String,
    pub right: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    /// Its mark and name; empty for items under no heading.
    pub title: Vec<Words>,
    pub count: Option<usize>,
    /// Its heading's own place, for one the cursor rests on.
    pub at: Option<i64>,
    pub cards: bool,
    /// Under a board's columns rather than one of them.
    pub under: bool,
    pub items: Vec<Entry>,
}

/// An item: a card or a row.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// Its place, which `Act` names it by.
    pub at: i64,
    /// Its mark, its number and its name.
    pub lead: Vec<Words>,
    /// What ends its first line: its state, how long ago.
    pub right: Vec<Words>,
    /// A table's cells, in place of its lead's name.
    pub cells: Vec<String>,
    /// What it holds, a paragraph each.
    pub body: Vec<Paragraph>,
    pub foot: Vec<Words>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Paragraph {
    pub label: Option<Words>,
    pub words: Vec<Words>,
}

/// The pane beside the items: what is chosen.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Beside {
    pub title: String,
    pub facts: Vec<Words>,
    pub text: Text,
    /// Which item's it is.
    pub of: String,
    /// The first of its lines shown, and the most that can be, by the lines
    /// the server scrolls it by.
    pub top: usize,
    pub last: usize,
    /// The first of the lines given (`Text::Lines`), of how many there are.
    pub from: usize,
    pub total: usize,
    /// The columns it was resized to, for a pane that is.
    pub cols: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Text {
    Markdown {
        text: String,
        /// The diagrams in it ready as pictures.
        diagrams: Vec<Diagram>,
    },
    /// Lines as its view drew them.
    Lines(Vec<Vec<Words>>),
}

/// A Mermaid diagram by its source, and the picture of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Diagram {
    pub source: String,
    pub key: u64,
    pub width: u32,
    pub height: u32,
}

/// What the mouse does in the window. Everything it does a key does too,
/// typed as in a terminal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Act {
    /// A view brought to the front, by its place.
    View(usize),
    /// Its own menu, as `m` opens it.
    ViewMenu(usize),
    /// The filter typed in, the view's or the list of views'.
    Filter,
    ViewsFilter,
    /// An item clicked: chosen, or, when it is, its menu.
    Row(i64),
    /// An item right-clicked: chosen, and its menu.
    RowMenu(i64),
    /// One of several views shown at once given the keys, by its cell.
    Cell(usize),
    /// An item clicked in one without them, by its cell: given the keys, and
    /// the item chosen only, though it is the one that view was left on.
    CellRow(usize, i64),
    /// The pane beside scrolled by this many lines, or made this wide.
    Scroll(i32),
    Resize(usize),
    /// How the pane beside was laid out: the most its first line shown can
    /// be, and the lines it shows.
    Fits {
        last: usize,
        rows: usize,
    },
    /// The window closed.
    Close,
}

impl Words {
    fn of(span: &Span<'_>) -> Words {
        Words::styled(&span.content, span.style)
    }

    fn styled(text: &str, style: Style) -> Words {
        Words {
            text: text.to_string(),
            fg: Color::of(style.fg.unwrap_or_default()),
            bold: style.add_modifier.contains(Modifier::BOLD),
            chip: style.bg.is_some(),
        }
    }

    fn toned(text: impl Into<String>, tone: Tone, m: &super::Mission) -> Words {
        Words::styled(&text.into(), tone.style(&m.snap.theme))
    }
}

/// Spans as words, those that look alike joined.
pub(super) fn words(spans: &[Span<'_>]) -> Vec<Words> {
    let mut out: Vec<Words> = Vec::new();
    for span in spans.iter().filter(|s| !s.content.is_empty()) {
        let now = Words::of(span);
        match out.last_mut() {
            Some(last) if (last.fg, last.bold, last.chip) == (now.fg, now.bold, now.chip) => {
                last.text.push_str(&now.text)
            }
            _ => out.push(now),
        }
    }
    out
}

/// A mark still: the client turns the ones that turn.
fn mark(mark: Mark, m: &super::Mission) -> Words {
    Words::of(&kit::mark(mark, 0, &m.snap.theme))
}

/// Mission control described, once it is drawn into `drawn`.
pub fn mission(m: &super::Mission, drawn: &Buffer) -> Mission {
    let groups = nav::listed(m).into_iter().map(|(g, held)| Group {
        name: g.name().to_string(),
        views: held
            .into_iter()
            .map(|place| Named {
                place,
                title: nav::title(m, place).to_string(),
                count: nav::fact(m, place, true).map(|(text, tone)| Words::toned(text, tone, m)),
            })
            .collect(),
    });
    let is_open = |f: &Option<crate::ui::menu::Filter>| f.as_ref().is_some_and(|f| f.is_open());
    let keys = if is_open(&m.nav_filter) {
        Keys::ViewsFilter
    } else if is_open(&m.filter) || m.focus == Some(Focus::Filter) {
        Keys::Filter
    } else if matches!(m.focus, Some(Focus::View(_) | Focus::Group(_))) {
        Keys::Views
    } else if m.pane_now() == Pane::Beside {
        Keys::Beside
    } else {
        Keys::List
    };
    let own = m.current().and_then(|v| Some((mission_view::of(v.id)?, v)));
    let mut subtitle = match own.map(|(own, v)| own.header_words(v, m)) {
        Some(said) => said.unwrap_or_default(),
        None if m.view == 0 => tabs_view::tabs_words(&m.snap.tabs, &m.snap.rules),
        None => String::new(),
    };
    if let Some(repo) = m.snap.repo_filter.as_ref().filter(|_| m.view == 0) {
        subtitle = format!("{subtitle} · filtered to {repo}");
    }
    let shown = m.grid_shown();
    let views = if shown.is_empty() {
        vec![view(m, 0, m.view, true, drawn)]
    } else {
        let focus = m.grid.as_ref().map_or(0, |g| g.focus);
        let cells = shown.into_iter();
        cells
            .map(|(cell, place)| view(m, cell, place, cell == focus, drawn))
            .collect()
    };
    Mission {
        groups: groups.collect(),
        nav_filter: m.nav_filter.as_ref().map(|f| f.described()),
        keys,
        title: nav::title(m, m.view).to_string(),
        subtitle: match subtitle.is_empty() {
            true => Vec::new(),
            false => vec![Words::toned(subtitle, Tone::Dim, m)],
        },
        filter: m.filter.as_ref().map(|f| f.described()),
        filters: m.current().and_then(View::columns).is_none(),
        naming: m.jump.as_ref().map(|j| j.text.clone()),
        note: m.note.clone(),
        views,
    }
}

/// The view at `place`, the one in front with what is chosen in it.
fn view(m: &super::Mission, cell: usize, place: usize, front: bool, drawn: &Buffer) -> Shown {
    let held = place.checked_sub(1).and_then(|i| m.snap.views.get(i));
    let kept = m.grid.as_ref().and_then(|g| g.cursors.get(cell).copied());
    let cursor = if front { m.cursor } else { kept.unwrap_or(0) };
    let mut shown = Shown {
        place,
        cell,
        title: nav::title(m, place).to_string(),
        front,
        chosen: cursor as i64,
        across: 1,
        ..Shown::default()
    };
    let Some(v) = held else {
        tabs(m, &mut shown);
        return shown;
    };
    shown.own = [super::keys_view::ID, super::settings_view::ID].contains(&v.id);
    let mut say = |text: &str, tone| shown.says.push(Words::toned(text, tone, m));
    if let Some(setup) = &v.data.setup {
        say(setup, Tone::Text);
        return shown;
    }
    if let Some(error) = &v.data.error {
        say(error, Tone::Failed);
    }
    if let Some(note) = v.data.head.get("note").and_then(|n| n.as_str()) {
        say(note, Tone::Dim);
    }
    if !v.loaded {
        say("Loading…", Tone::Dim);
        return shown;
    }
    if v.data.items.is_empty() {
        if v.data.error.is_none() {
            say(
                v.data.empty.as_deref().unwrap_or("Nothing here."),
                Tone::Dim,
            );
        }
        return shown;
    }
    match v.columns() {
        Some(columns) => {
            shown.board = true;
            shown.sections = board(m, v, columns);
        }
        None => {
            let columns = v.data.columns.iter().map(|c| Column {
                heading: c.heading.clone(),
                right: c.right,
            });
            shown.columns = columns.collect();
            shown.totals = v.data.footer.clone();
            shown.sections = sections(m, v, cursor);
        }
    }
    if front {
        shown.beside = beside(m, v, drawn);
    }
    shown
}

/// A board's columns, then the last, the week's, under them.
fn board(m: &super::Mission, v: &View, columns: &[&str]) -> Vec<Section> {
    let last = columns.len().saturating_sub(1);
    let of = |i: usize, column: &str| {
        let past = i == last;
        let items = v.data.items.iter().enumerate();
        let items: Vec<Entry> = items
            .filter(|(_, item)| item.group.as_deref() == Some(column))
            .map(|(at, item)| board_view::entry(m, v, at as i64, item, past))
            .collect();
        let (title, tone) = match past {
            true => (board_view::week_title(v), Tone::Dim),
            false => (column, board_view::column_tone(column)),
        };
        Section {
            title: vec![Words::toned(title, tone, m)],
            count: Some(items.len()),
            cards: true,
            under: past,
            items,
            ..Section::default()
        }
    };
    let all = columns.iter().enumerate().map(|(i, c)| of(i, c));
    all.filter(|s| !s.under || !s.items.is_empty()).collect()
}

/// A view's items under their headings, or each run of one group; no more
/// than `MOST_ROWS` of them, those around the cursor.
fn sections(m: &super::Mission, v: &View, cursor: isize) -> Vec<Section> {
    let items = &v.data.items;
    let last = items.len().saturating_sub(MOST_ROWS);
    let first = (cursor.max(0) as usize).saturating_sub(MOST_ROWS / 2);
    let first = first.min(last);
    let mut out: Vec<Section> = Vec::new();
    let mut group: Option<&str> = None;
    let mut under_heading = false;
    for (at, item) in items.iter().enumerate().skip(first).take(MOST_ROWS) {
        if views::is_header(item) {
            let passed = views::grouped(&v.id) && views::passed_over(item, m.week_only_hidden());
            let count = item.data.get("count").and_then(|n| n.as_u64());
            out.push(Section {
                title: vec![Words::toned(item.title.clone(), Tone::Dim, m)],
                count: count.map(|n| n as usize),
                at: (!passed).then_some(at as i64),
                ..Section::default()
            });
            (group, under_heading) = (None, true);
            continue;
        }
        let named = item.group.as_deref();
        let new = out.is_empty() || !under_heading && named != group;
        if new {
            let title = named.map(|g| Words::toned(g, Tone::Dim, m));
            out.push(Section {
                title: title.into_iter().collect(),
                ..Section::default()
            });
        }
        group = named;
        if let Some(section) = out.last_mut() {
            section
                .items
                .push(row(m, v, at as i64, item, at as isize == cursor));
        }
    }
    out
}

/// A row of a view with no cards of its own, as the plain list has it.
fn row(m: &super::Mission, v: &View, at: i64, item: &Item, chosen: bool) -> Entry {
    let theme = &m.snap.theme;
    let text = |s: &str| Words::toned(s, Tone::Text, m);
    let dim = |s: &str| Words::toned(s, Tone::Dim, m);
    let first = if v.id == ci_view::ID {
        mark(
            match views::ci_state(item) {
                "running" => Mark::Working,
                "passing" => Mark::Passed,
                _ => Mark::Failed,
            },
            m,
        )
    } else {
        Words::of(&render::item_mark(item, theme))
    };
    let mut entry = Entry {
        at,
        lead: vec![first, text(&item.title)],
        cells: item.cells.clone(),
        ..Entry::default()
    };
    if let Some(key) = keymap::key_of(item) {
        entry.lead = vec![
            Words::styled(key, Tone::Text.bold(theme)),
            text(&item.title),
        ];
        if keymap::yours_of(item) {
            entry.right = words(&kit::chip("yours", Tone::Needs, false, theme));
        }
    }
    let detail = match history::notice_of(item) {
        Some((sidebar, led_to)) => {
            let said = [led_to, sidebar].into_iter().filter(|s| !s.is_empty());
            said.collect::<Vec<_>>().join(" · ")
        }
        None => item.detail.clone(),
    };
    let mut body = Vec::new();
    if item.lines.is_empty() {
        body.push(detail);
    } else {
        body.push(item.lines.join("\n"));
    }
    if chosen {
        body.extend(item.more.iter().cloned());
    }
    let body = body.into_iter().filter(|s| !s.trim().is_empty());
    entry.body = body
        .map(|s| Paragraph {
            label: None,
            words: vec![dim(&s)],
        })
        .collect();
    if let Some(value) = item.data.get("value").and_then(|v| v.as_str()) {
        entry.right.push(text(value));
        let mut chip = |said, tone| {
            entry
                .right
                .extend(words(&kit::chip(said, tone, false, theme)))
        };
        if item.data["computer"] == true {
            chip(super::settings_view::COMPUTER_CHIP, Tone::Dim);
        }
        if item.data["changed"] == true {
            chip("changed", Tone::Needs);
        }
    }
    let now = jiff::Timestamp::from_second(m.snap.now_secs)
        .unwrap_or_default()
        .to_zoned(m.snap.tz.clone());
    let when = mission_view::of(v.id)
        .and_then(|own| own.row_when(item, &now, 100))
        .unwrap_or_else(|| render::when(item, m.snap.now_secs));
    if !when.is_empty() {
        entry.right.push(Words::toned(when, Tone::Faint, m));
    }
    entry
}

/// The Tabs view (board 238): the line of the note worked continuously, the
/// cards by what their Claude is doing, then the shelf.
fn tabs(m: &super::Mission, shown: &mut Shown) {
    let snap = &m.snap;
    let cols = m.laid().0 as usize;
    shown.across = tabs_view::across(cols);
    if let Some(pilot) = &snap.pilot {
        let line = Entry {
            at: -1,
            lead: vec![
                Words::styled("AUTO", Tone::Accent.bold(&snap.theme)),
                Words::toned(pilot.note.clone(), Tone::Text, m),
            ],
            right: vec![Words::toned(pilot.facts(), Tone::Dim, m)],
            ..Entry::default()
        };
        shown.sections.push(Section {
            items: vec![line],
            ..Section::default()
        });
    }
    let folded = tabs_view::shelf_folded(cols, m.shelf_open);
    let repos = tabs_view::repos_folded(m);
    let mut at = 0;
    for (stage, held) in tabs_view::tab_groups(&snap.tabs, &snap.rules) {
        let tone = match stage.mark() {
            Some(mark) => mark.look().1,
            None => Mark::of_badge(stage.color()).look().1,
        };
        let mut section = Section {
            title: stage.mark().map(|s| mark(s, m)).into_iter().collect(),
            count: Some(held.len()),
            cards: !tabs_view::on_shelf(stage),
            ..Section::default()
        };
        section.title.push(Words::toned(stage.title(), tone, m));
        if tabs_view::stage_folded(stage, folded, repos) {
            // Its label alone, which Enter opens.
            section.at = Some(at);
            at += 1;
        } else {
            for &i in &held {
                section
                    .items
                    .push(tab_card::entry(&snap.tabs[i], at, section.cards, m));
                at += 1;
            }
        }
        shown.sections.push(section);
    }
    if snap.tabs.is_empty() {
        shown.says.push(Words::toned("No tabs.", Tone::Dim, m));
    }
}

/// A tab's mark, as its card and its line lead with it.
pub(super) fn tab_mark(tab: &model::TabModel, m: &super::Mission) -> Words {
    mark(Mark::of_badge(model::badge_state(tab, &m.snap.rules)), m)
}

/// What the view in front shows beside its items: the chosen one's
/// description, else what its own drawing says there.
fn beside(m: &super::Mission, v: &View, drawn: &Buffer) -> Option<Beside> {
    let rows: Vec<&HitBox> = m
        .hits
        .iter()
        .filter(|h| matches!(h.spot, Spot::Side(_)))
        .collect();
    let last = m.side_last().unwrap_or(0);
    let mut shown = Beside {
        title: String::new(),
        facts: Vec::new(),
        text: Text::Lines(Vec::new()),
        top: m.side_top().min(last),
        last,
        from: 0,
        total: 0,
        of: m.side_key().unwrap_or_default(),
        cols: m.side_widths.get(&v.key()).copied(),
    };
    if let Some((text, place)) = render::description_beside(m)
        && let Some(item) = m.chosen_item()
    {
        shown.title = item.title.clone();
        shown.facts = board_view::facts(m, v, item);
        shown.text = Text::Markdown {
            text: text.to_string(),
            diagrams: ready_diagrams(m, text, place),
        };
        return Some(shown);
    }
    let mut lines: Vec<Vec<Words>> = rows
        .iter()
        .map(|h| {
            let line = (h.x0..=h.x1).filter_map(|x| {
                let cell = drawn.cell((x + m.view_left(), h.y))?;
                // A picture's place, which no text says.
                let text = match cell.symbol().contains('\u{10EEEE}') {
                    true => " ",
                    false => cell.symbol(),
                };
                Some(Span::styled(text.to_string(), cell.style()))
            });
            let mut line = words(&line.collect::<Vec<_>>());
            for words in &mut line {
                // A cell's own background isn't a chip's.
                words.chip = false;
            }
            if let Some(last) = line.last_mut() {
                last.text.truncate(last.text.trim_end().len());
            }
            line
        })
        .collect();
    let blank = |l: &Vec<Words>| l.iter().all(|w| w.text.trim().is_empty());
    while lines.last().is_some_and(blank) {
        lines.pop();
    }
    let drawn_last = m.side_drawn_last().unwrap_or(0);
    shown.from = m.side_top().min(drawn_last);
    shown.total = match drawn_last {
        0 => lines.len(),
        more => more + rows.len(),
    };
    shown.text = Text::Lines(lines);
    (!rows.is_empty()).then_some(shown)
}

fn ready_diagrams(m: &super::Mission, text: &str, place: &str) -> Vec<Diagram> {
    if m.snap.diagrams.is_empty() {
        return Vec::new();
    }
    let sources = super::diagrams::sources(text, place).into_iter();
    sources
        .filter_map(|source| {
            let key = Wanted::Diagram(source.clone()).key();
            let ready = m.snap.diagrams.get(&key)?;
            let (width, height) = ready.image.dimensions();
            Some(Diagram {
                source,
                key: ready.content,
                width,
                height,
            })
        })
        .collect()
}

/// Every diagram shown, by the key made of its pixels until the client's is
/// known (`name_diagrams`).
pub fn diagrams(m: &Mission) -> impl Iterator<Item = &Diagram> {
    let beside = m.views.iter().filter_map(|v| v.beside.as_ref());
    beside.flat_map(|b| match &b.text {
        Text::Markdown { diagrams, .. } => &diagrams[..],
        Text::Lines(_) => &[],
    })
}

/// Names each diagram by the key its picture was sent under.
pub fn name_diagrams(m: &mut Mission, sent: &std::collections::HashMap<u64, u64>) {
    for beside in m.views.iter_mut().filter_map(|v| v.beside.as_mut()) {
        if let Text::Markdown { diagrams, .. } = &mut beside.text {
            diagrams.retain_mut(|d| {
                let key = sent.get(&d.key).copied();
                d.key = key.unwrap_or_default();
                key.is_some()
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::render::tests::{list_view, mission as mission_of};
    use ratatui::layout::Rect;

    #[test]
    fn a_board_is_its_columns_the_weeks_under_them_and_the_chosen_ones_description() {
        let pr = |n: u64, column: &str| {
            Item::new(n.to_string(), format!("#{n} PR {n}"))
                .group(column)
                .data(serde_json::json!({
                    "pr": { "number": n }, "author": "ana", "body": "**Why** it matters",
                }))
        };
        let items = vec![pr(1, "In review"), pr(2, "Approved"), pr(3, "Merged")];
        let view = list_view(board_view::PRS, "PRs", items);
        let mut m = mission_of(vec![], vec![view]);
        (m.view, m.cursor, m.size) = (1, 1, (180, 60));
        let said = mission(&m, &Buffer::empty(Rect::new(0, 0, 180, 60)));

        assert_eq!((said.title.as_str(), said.filters), ("PRs", false));
        let shown = &said.views[0];
        assert!(shown.board);
        let held = |s: &Section| (s.under, s.items.iter().map(|e| e.at).collect::<Vec<_>>());
        let all: Vec<_> = shown.sections.iter().map(held).collect();
        assert_eq!(all.len(), crate::sources::prboard::COLUMNS.len());
        assert_eq!(all.last(), Some(&(true, vec![2])), "the week's, under them");
        assert!(all.contains(&(false, vec![0])) && all.contains(&(false, vec![1])));
        assert_eq!(shown.chosen, 1);
        let beside = shown.beside.as_ref().expect("its description");
        assert_eq!(beside.title, "#2 PR 2");
        let Text::Markdown { text, .. } = &beside.text else {
            panic!("{beside:?}");
        };
        assert_eq!(text, "**Why** it matters");
    }
}

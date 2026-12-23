//! The PR and ticket boards (`MissionView`, UX 2.0's boards 0c, 13 and
//! 14): the PRs your tabs' repositories have and your Linear issues, each a
//! card in the column where it stands, the week's merged or done ones in a
//! row under the columns, and the chosen one's description beside the
//! board or under it. Both are one board (`board_cards`), told apart by
//! the cards' faces and the pane's field; their menus are
//! `board_choices`, which the Inbox's are too.

use crate::mission::page::{self, Paged, Stop};
use ratatui::style::Style;
use ratatui::text::Span;
use serde_json::Value;

use super::choices::{Choice, Ctx, Do, Work, choice, names, pr_places, tab_naming, text};
use super::described::{Entry, Paragraph, Words, words};
use super::mission_view::{Asking, Beside, Canvas, Hints, MissionView};
use super::render::{
    ACCENT, About, BOARD_MIN, Picture, RED, Row, SIDE_AT, SIDE_W, board_hits, bold, fg, more_lit,
    pane_beside, pane_under, ready_diagrams, side_width, with_description,
};
use super::view_acts::{Facts, Whole};
use super::views::{Group, View, ViewId};
use super::{HitBox, Mission, Spot};
use crate::items::{Item, Target, ViewData};
use crate::mux::server::{ClientId, Server};
use crate::repos::Way;
use crate::sidebar::model::{self, TabModel};
use crate::sidebar::render::Line;
use crate::sidebar::text;
use crate::sources::Sources;
use crate::tickets::Kept;
use crate::ui::Theme;
use crate::ui::kit::{self, Mark, Tone};
use crate::ui::when::{self, Said};
use crate::views::markdown::Images;

/// Your pull requests by where they stand.
pub const PRS: ViewId = ViewId::new("prs");
/// Your Linear issues by state.
pub const TICKETS: ViewId = ViewId::new("tickets");

pub struct PrsView;
pub struct TicketsView;

impl MissionView for PrsView {
    fn hidden_in_cell(&self, view: &View, item: &Item, rows: usize, _today: bool) -> bool {
        hidden_in_cell(view, item, rows)
    }

    /// Every PR read again, and those waiting on your review.
    fn whole_acts(&self, _items: &[Item], _shown: &[Item], f: &Facts) -> Vec<(String, Whole)> {
        if !f.github {
            return Vec::new();
        }
        vec![
            (
                "Read every PR again now".to_string(),
                Whole::Refresh(crate::sources::PRS),
            ),
            (
                "Open the PRs waiting on your review on GitHub".to_string(),
                Whole::Do(Do::Open("https://github.com/pulls/review-requested".into())),
            ),
        ]
    }

    fn id(&self) -> ViewId {
        PRS
    }

    fn title(&self) -> &'static str {
        "PRs"
    }

    fn about(&self) -> &'static str {
        "your pull requests by where they stand"
    }

    fn detail(&self) -> &'static str {
        "Columns Draft, In review, Changes asked, Approved, Landing (each PR's place in its repository's way) and Merged in the last 7 days, from the repositories your tabs are in, with checks and reviews. Needs GitHub; Settings' \"PR board\" (pr_board)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "github", "pr"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Code, 0)
    }

    /// The PR source's, each with where it is landing.
    fn data(&self, s: &mut Server, _asking: &Asking<'_>) -> Option<ViewData> {
        let mut d = s.part::<Sources>().view(crate::sources::PRS)?.clone();
        d.items = s.landing_prs(d.items);
        Some(d)
    }

    fn columns(&self) -> Option<&'static [&'static str]> {
        Some(crate::sources::prboard::COLUMNS)
    }

    fn nav(&self, view: &View) -> (usize, Tone) {
        let items = view
            .data
            .items
            .iter()
            .filter(|i| !super::views::is_header(i));
        (items.count(), Tone::Dim)
    }

    fn hints(&self, _v: &View, _m: &Mission) -> Hints {
        HINTS
    }

    fn beside(&self) -> Option<Beside> {
        Some(beside("body", crate::views::pr::PLACE))
    }

    fn side_step(&self, m: &Mission, v: &View, by: isize) -> Option<isize> {
        Some(columns_step(m, v, by))
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        draw(v, crate::sources::prboard::COLUMNS, m, c);
    }

    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        board_choices(item, ctx)
    }

    /// Its title, which a source's line in the sidebar may cut.
    fn notice_whole(&self) -> bool {
        true
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }
}

impl MissionView for TicketsView {
    fn hidden_in_cell(&self, view: &View, item: &Item, rows: usize, _today: bool) -> bool {
        hidden_in_cell(view, item, rows)
    }

    /// Every ticket read again, a ticket shaped in the front pane's
    /// repository, and where its source lists them.
    fn whole_acts(&self, items: &[Item], _shown: &[Item], f: &Facts) -> Vec<(String, Whole)> {
        let mut out = Vec::new();
        if f.linear {
            out.push((
                "Read tickets again now".to_string(),
                Whole::Refresh(crate::sources::TICKETS),
            ));
        }
        let source = f.tickets.and_then(Kept::source);
        let service_on = source.is_none_or(|s| f.on(s));
        if let Some(dir) = f.dir.as_ref().filter(|_| service_on) {
            out.push((
                Kept::shape_label(f.tickets).to_string(),
                Whole::Shape {
                    dir: dir.clone(),
                    source: f.tickets.map(|k| k.key().to_string()),
                },
            ));
        }
        // Where the source lists its tickets, while it is on.
        if let Some((label, url)) = source
            .filter(|s| f.on(*s))
            .and_then(|s| s.tickets_link(items, f.repo.as_deref()))
        {
            out.push((label, Whole::Do(Do::Open(url))));
        }
        out
    }

    fn id(&self) -> ViewId {
        TICKETS
    }

    fn title(&self) -> &'static str {
        "Tickets"
    }

    fn about(&self) -> &'static str {
        "your Linear issues by state"
    }

    fn detail(&self) -> &'static str {
        "Columns Todo, In progress, In review and Done, then the tickets canceled, in the last 7 days, an urgent one marked as needing you. Enter starts work or shapes it in a new tab. Needs Linear; Settings' \"Ticket board\" (ticket_board)."
    }

    fn tags(&self) -> &'static [&'static str] {
        &["mission", "linear", "ticket"]
    }

    fn place(&self) -> (Group, u8) {
        (Group::Code, 1)
    }

    fn data(&self, s: &mut Server, _asking: &Asking<'_>) -> Option<ViewData> {
        s.part::<Sources>().view(crate::sources::TICKETS).cloned()
    }

    fn columns(&self) -> Option<&'static [&'static str]> {
        Some(crate::sources::tickets::COLUMNS)
    }

    fn nav(&self, view: &View) -> (usize, Tone) {
        let items = view
            .data
            .items
            .iter()
            .filter(|i| !super::views::is_header(i));
        (items.count(), Tone::Dim)
    }

    fn hints(&self, _v: &View, _m: &Mission) -> Hints {
        HINTS
    }

    fn beside(&self) -> Option<Beside> {
        Some(beside("description", crate::views::ticket::PLACE))
    }

    fn side_step(&self, m: &Mission, v: &View, by: isize) -> Option<isize> {
        Some(columns_step(m, v, by))
    }

    fn draw(&self, v: &View, m: &Mission, c: Canvas<'_>) {
        draw(v, crate::sources::tickets::COLUMNS, m, c);
    }

    fn item_choices(&self, item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
        board_choices(item, ctx)
    }

    fn act(&self, _s: &mut Server, _client: ClientId, _item: &str, _act: &str) -> Option<String> {
        None
    }
}

/// Both boards' footer: columns and rows, no filter.
const HINTS: Hints = Hints {
    moves: &[("hl", "column"), ("jk", "move")],
    enter: "actions",
    menu: "view actions",
    rest: &[],
};

/// The pane beside either board, its item's Markdown `field` read for
/// `place`.
fn beside(field: &'static str, place: &'static str) -> Beside {
    Beside {
        at: SIDE_AT,
        share: SIDE_W,
        board_min: BOARD_MIN,
        board_at: 0,
        field,
        place,
    }
}

/// Either board, or the list while it isn't set up or loaded; why its
/// last look failed over the columns.
fn draw(v: &View, columns: &[&str], m: &Mission, c: Canvas<'_>) {
    let Canvas {
        cols,
        rows,
        lines,
        hits,
        pictures,
        ..
    } = c;
    if v.data.setup.is_some() || !v.loaded {
        super::render::list(v, cols, rows, m, 0, lines, hits);
        return;
    }
    if let Some(e) = &v.data.error {
        for w in text::wrap(e, cols.saturating_sub(4)) {
            lines.push(
                Row::default()
                    .put(format!("  {w}"), fg(RED))
                    .take()
                    .line(cols, None),
            );
        }
    }
    let top = lines.len();
    let room = rows.saturating_sub(1 + top);
    *pictures = board_cards(v, columns, cols, room, m, &m.snap.theme, top, lines, hits);
}

/// A PR's or ticket's menu, on a board or in the Inbox: the tab where it is
/// open, work started on it in a new tab, closing a ticket, then opening it
/// and copying it.
pub fn board_choices(item: &Item, ctx: &Ctx<'_>) -> Vec<Choice> {
    let mut out = Vec::new();
    let url = text(&item.data, "/url").to_string();
    let url = if url.is_empty() {
        match &item.target {
            Target::Url(u) => u.clone(),
            _ => String::new(),
        }
    } else {
        url
    };
    let number = item.data.pointer("/pr/number").and_then(Value::as_u64);
    let repo = text(&item.data, "/pr/repo");
    if let Some(n) = number
        && crate::worktree::PR_URL.is_match(&url)
    {
        let (tab, dir) = pr_places(ctx, n, repo);
        if let Some(t) = tab {
            out.push(choice(
                't',
                format!("Go to tab {}, where it is open", t.index),
                Do::GoTo(t.id),
            ));
        }
        out.push(choice(
            'w',
            "Work on it in a new tab (wtpr)",
            Do::StartIn {
                dir,
                work: Work::Pr {
                    url: url.clone(),
                    prompt: None,
                },
            },
        ));
    }
    let ticket = text(&item.data, "/ticket").to_string();
    if crate::worktree::TICKET_ID.is_match(&ticket) {
        if let Some(t) = tab_naming(ctx.tabs, &ticket) {
            out.push(choice(
                't',
                format!("Go to tab {}, where it is open", t.index),
                Do::GoTo(t.id),
            ));
        }
        let team = ticket.split('-').next().unwrap_or("");
        let dir = ctx
            .tabs
            .iter()
            .filter(|t| t.path.is_some())
            .find(|t| names(t, &format!("{}-\\d+", regex::escape(team))))
            .and_then(|t| t.path.clone())
            .unwrap_or_else(|| ctx.home.clone());
        out.push(choice(
            'w',
            "Start work on it in a new tab (wt)",
            Do::StartIn {
                dir: dir.clone(),
                work: Work::Ticket(ticket.clone()),
            },
        ));
        out.push(choice(
            's',
            "Shape it in a new tab (shape)",
            Do::StartIn {
                dir,
                work: Work::Shape(ticket.clone()),
            },
        ));
        out.push(choice(
            'D',
            "Close it in Linear (its team's Done)",
            Do::CloseTicket {
                ticket: ticket.clone(),
                title: item.title.clone(),
            },
        ));
    }
    if !url.is_empty() {
        out.push(choice(
            'v',
            "Read it here, in a pane beside",
            Do::ReadHere(url.clone()),
        ));
        out.push(choice('o', "Open it in the browser", Do::Open(url.clone())));
    }
    if !ticket.is_empty() {
        out.push(choice(
            'y',
            format!("Copy its ID ({ticket})"),
            Do::Copy(ticket),
        ));
    } else if !url.is_empty() {
        out.push(choice('y', "Copy its link", Do::Copy(url)));
    }
    out
}

/// A UX 2.0 board card's five lines and the blank one under it.
const BOARD_CARD_TALL: usize = 6;
/// The PR and ticket boards' week row: its rule, label and blank line, and
/// a card.
const WEEK_ROWS: usize = 3 + BOARD_CARD_TALL - 1;

/// Whether the PR and ticket boards (UX 2.0's) show their last column, the
/// week's merged or closed row, under a body `body` rows tall: only with
/// room for a card above it.
pub fn week_row_fits(body: usize) -> bool {
    cards_fit(body.saturating_sub(WEEK_ROWS))
}

/// Whether the PR and ticket boards (UX 2.0's) have room for a row of cards
/// under their column headings in a body `body` rows tall.
pub fn cards_fit(body: usize) -> bool {
    body >= 2 + BOARD_CARD_TALL
}

/// UX 2.0's PR and ticket boards, drawn with the kit's board (board 0c) as
/// boards 10 and 19 draw them: a column per place an item stands, its head
/// in the state's tone with its count, each item a card (its number or ID
/// in the accent on the top edge, its checks' mark or its priority at the
/// edge's right end, its title on up to two lines, then a dim line about
/// it); the chosen card the kit's accent bar. The views' last group (the
/// PRs merged and the tickets canceled in the last week) is a row of the
/// same cards, faint, under the columns, each saying when. The chosen
/// item's description, through Markdown, sits beside them on a screen
/// `SIDE_AT` wide and under them on a narrower one with the room, and the
/// diagrams it draws as pictures come back, for the frame to place.
#[allow(clippy::too_many_arguments)]
fn board_cards(
    view: &View,
    columns: &[&str],
    cols: usize,
    body: usize,
    m: &Mission,
    theme: &Theme,
    top_row: usize,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
) -> Vec<Picture> {
    let tickets = view.id == TICKETS;
    let (columns, week) = columns.split_at(columns.len().saturating_sub(1));
    let in_group = |group: &str| -> Vec<(usize, &Item)> {
        view.data
            .items
            .iter()
            .enumerate()
            .filter(|(_, i)| i.group.as_deref() == Some(group))
            .collect()
    };
    let week_items = week.first().map(|w| in_group(w)).unwrap_or_default();
    let side_w = side_width(m, &view.key(), cols);
    let chosen_item = usize::try_from(m.cursor)
        .ok()
        .and_then(|c| view.data.items.get(c));
    let board_w = cols - side_w;
    let face = |item: &Item| {
        if tickets {
            ticket_face(item, m, theme)
        } else {
            pr_face(item, m, theme)
        }
    };
    let card_of = |index: usize, item: &Item, past: bool| {
        let chosen = index as isize == m.cursor;
        let hovered = !chosen && m.hover == Some(Spot::Index(index as isize));
        let mut face = face(item);
        if past {
            face.meta = vec![Span::styled(
                week_words(item, tickets, m.snap.now_secs),
                fg(theme.faint),
            )];
        }
        face_card(face, chosen, hovered, past, theme)
    };
    // The week's row when it has anything and the columns keep room for a
    // card.
    let week_h = if !week_items.is_empty() && week_row_fits(body) {
        WEEK_ROWS
    } else {
        0
    };
    let held: Vec<Vec<(usize, &Item)>> = columns.iter().map(|c| in_group(c)).collect();
    let board_columns: Vec<kit::BoardColumn> = columns
        .iter()
        .zip(&held)
        .map(|(column, items)| kit::BoardColumn {
            name: column.to_string(),
            tone: column_tone(column),
            cards: items
                .iter()
                .map(|(i, item)| card_of(*i, item, false))
                .collect(),
        })
        .collect();
    let drawn = kit::board(&board_columns, board_w, body - week_h, more_lit(m), theme);
    board_hits(&drawn, top_row, hits, |c, i| held[c][i].0, week_h);
    let cards_y = top_row + drawn.cards_y;
    let mut rows = drawn.lines;
    let under = side_w == 0 && chosen_item.is_some();
    if !under {
        rows.resize(body - week_h, Vec::new());
    }
    if week_h > 0 {
        let title = week_title(view);
        rows.push(vec![kit::head_rule(board_w, theme)]);
        rows.push(kit::label(
            title,
            Tone::Dim,
            Some(week_items.len()),
            board_w.saturating_sub(1),
            theme,
        ));
        rows.push(Vec::new());
        // As many cards as fit, as wide as the columns', from the one that
        // keeps the chosen in sight.
        let k = ((board_w + 1) / (kit::BOARD_COLUMN_MIN + 1)).clamp(1, columns.len().max(1));
        let w = (board_w.saturating_sub(k - 1) / k).max(1);
        let across = ((board_w + 1) / (w + 1)).max(1);
        let chosen_at = week_items.iter().position(|(i, _)| *i as isize == m.cursor);
        let first = chosen_at.map_or(0, |c| (c + 1).saturating_sub(across));
        let shown: Vec<&(usize, &Item)> = week_items.iter().skip(first).take(across).collect();
        let cards: Vec<Vec<Vec<Span<'static>>>> = shown
            .iter()
            .map(|(index, item)| kit::board_card(&card_of(*index, item, true), w, theme))
            .collect();
        let tall = cards.iter().map(Vec::len).max().unwrap_or(0);
        let y = top_row + rows.len();
        // C-d and C-u count the week's cards, those past the row's ends
        // too, on the one row they share.
        for (index, _) in &week_items {
            let (stop, row) = (Stop::Row(*index as isize), y as i32 - cards_y as i32);
            hits.push(page::mark(cards_y, Paged::Stop { stop, row }));
        }
        for (c, ((index, _), card)) in shown.iter().zip(&cards).enumerate() {
            for dy in 0..card.len() {
                hits.push(HitBox {
                    y: (y + dy) as u16,
                    x0: (c * (w + 1)) as u16,
                    x1: (c * (w + 1) + w).saturating_sub(1) as u16,
                    spot: Spot::Index(*index as isize),
                });
            }
        }
        for line in 0..tall {
            let mut spans = Vec::new();
            for card in &cards {
                spans.extend(text::fit_spans(
                    card.get(line).cloned().unwrap_or_default(),
                    w,
                    Style::new(),
                ));
                spans.push(Span::raw(" "));
            }
            rows.push(text::fit_spans(spans, board_w, Style::new()));
        }
    }
    let images = ready_diagrams(m);
    let about_w = if under { board_w } else { side_w };
    let about = chosen_item.filter(|_| about_w > 0).map(|item| {
        if tickets {
            ticket_about(item, about_w, theme, images.as_ref())
        } else {
            pr_about(item, about_w, theme, images.as_ref())
        }
    });
    let pictures = if under {
        pane_under(about, &mut rows, body, board_w, m, top_row, hits, theme)
    } else {
        pane_beside(
            about, &mut rows, body, board_w, side_w, m, top_row, hits, theme,
        )
    };
    lines.extend(rows.into_iter().map(|spans| Line { spans, fill: None }));
    pictures
}

/// The name of the row under a board's columns.
pub(super) fn week_title(view: &View) -> &'static str {
    if view.id == TICKETS {
        "Closed this week"
    } else {
        "Merged this week"
    }
}

/// An item's card as data: its number, what its edge says, its title and
/// the line under it, or for one in the week's row when and by whom.
pub(super) fn entry(m: &Mission, view: &View, at: i64, item: &Item, past: bool) -> Entry {
    let theme = &m.snap.theme;
    let tickets = view.id == TICKETS;
    let face = match tickets {
        true => ticket_face(item, m, theme),
        false => pr_face(item, m, theme),
    };
    let faint = past || face.done;
    let label = if faint { fg(theme.faint) } else { bold(ACCENT) };
    let title = if faint { theme.faint } else { theme.text };
    let foot = match past {
        true => vec![Span::styled(
            week_words(item, tickets, m.snap.now_secs),
            fg(theme.faint),
        )],
        false => face.meta,
    };
    Entry {
        at,
        lead: words(&[Span::styled(face.label, label)]),
        right: words(&face.right),
        body: vec![Paragraph {
            label: None,
            words: words(&[Span::styled(face.title, fg(title))]),
        }],
        foot: words(&foot),
        ..Entry::default()
    }
}

/// The line of facts under the chosen item's title in the pane beside.
pub(super) fn facts(m: &Mission, view: &View, item: &Item) -> Vec<Words> {
    let theme = &m.snap.theme;
    match view.id {
        PRS => words(&pr_facts(item, theme)),
        TICKETS => words(&ticket_facts(item, theme)),
        _ => Vec::new(),
    }
}

/// A board column's tone: where a PR or ticket stands, as the kit marks it.
pub(super) fn column_tone(column: &str) -> Tone {
    match column {
        "In progress" => Tone::Needs,
        "In review" => Tone::Working,
        "Changes asked" => Tone::Failed,
        "Approved" | "Done" => Tone::Done,
        "Landing" => Tone::Landing,
        _ => Tone::Dim,
    }
}

/// What a board's card says of an item: its number or ID on the top edge,
/// what sits at the edge's right end, its title, and the line under it.
struct Face {
    label: String,
    right: Vec<Span<'static>>,
    title: String,
    meta: Vec<Span<'static>>,
    /// A ticket done: its ID and title faint, the title struck through.
    done: bool,
}

/// A board's card of an item's face: its label in the accent (faint for a
/// done ticket or the week's row), its title, its meta as its fact line.
fn face_card(face: Face, chosen: bool, hovered: bool, past: bool, theme: &Theme) -> kit::BoardCard {
    let name = if past || face.done {
        fg(theme.faint)
    } else {
        bold(ACCENT)
    };
    kit::BoardCard {
        mark: None,
        name: Span::styled(face.label, name),
        state: face.right,
        title: face.title,
        title_look: if past {
            kit::Title::Past
        } else if face.done {
            kit::Title::Struck
        } else {
            kit::Title::Live
        },
        facts: [face.meta]
            .into_iter()
            .filter(|line| text::spans_width(line) > 0)
            .collect(),
        meter: None,
        chosen,
        hovered,
    }
}

/// The tab working on an item, as a card says it: `tab 3` and its mark.
fn tab_words(tab: &TabModel, m: &Mission, theme: &Theme) -> Vec<Span<'static>> {
    let mark = Mark::of_badge(model::badge_state(tab, &m.snap.rules));
    vec![
        Span::styled(format!("tab {} · ", tab.index), fg(theme.dim)),
        kit::mark(mark, m.snap.frame, theme),
    ]
}

/// A PR's card: its number, its checks' mark, its title without the
/// number, and the tab working on it, else its reviewers, else its
/// repository, review and place in the queue.
fn pr_face(item: &Item, m: &Mission, theme: &Theme) -> Face {
    let number = item.data["pr"]["number"].as_u64();
    let title = item
        .title
        .split_once(' ')
        .filter(|(n, _)| n.starts_with('#'))
        .map_or(item.title.as_str(), |(_, t)| t);
    let repo = item.data["pr"]["repo"].as_str().unwrap_or("");
    let tab = number.and_then(|n| m.pr_tab(n, repo));
    let queued = item.group.as_deref() == Some(crate::sources::prboard::LANDING);
    // Landing, its place in its repository's way (board 195): its train,
    // or its place in GitHub's queue.
    let landing = item.data["landing"]
        .as_str()
        .filter(|w| queued && !w.is_empty());
    let meta = match (tab, item.data["reviewers"].as_str()) {
        // Its place in its way, then the tab it is open in.
        _ if landing.is_some() => {
            let mut words = vec![Span::styled(
                landing.unwrap_or_default().to_string(),
                Tone::Landing.style(theme),
            )];
            if let Some(t) = tab {
                words.push(Span::styled(" · ", fg(theme.dim)));
                words.extend(tab_words(t, m, theme));
            }
            words
        }
        (Some(t), _) => tab_words(t, m, theme),
        (None, Some(r)) if !queued && !r.is_empty() => {
            vec![Span::styled(r.to_string(), fg(theme.dim))]
        }
        _ => vec![Span::styled(
            item.data["meta"].as_str().unwrap_or("").to_string(),
            fg(theme.dim),
        )],
    };
    Face {
        label: format!("#{}", item.data["pr"]["number"]),
        right: checks_mark(item)
            .map(|c| vec![kit::mark(c, 0, theme)])
            .unwrap_or_default(),
        title: title.to_string(),
        meta,
        done: false,
    }
}

/// A PR's checks as the kit's mark.
fn checks_mark(item: &Item) -> Option<Mark> {
    match item.data["checks"].as_str() {
        Some("success") => Some(Mark::Passed),
        Some("failure") => Some(Mark::Failed),
        Some("pending") => Some(Mark::Pending),
        _ => None,
    }
}

/// A ticket's priority as marks in their tone: `!!!` urgent, `!!` high,
/// `!` medium, nothing for low or none.
fn priority_marks(item: &Item, theme: &Theme) -> Option<Span<'static>> {
    let (marks, tone) = match item.data["priority"].as_u64() {
        Some(1) => ("!!!", Tone::Failed),
        Some(2) => ("!!", Tone::Needs),
        Some(3) => ("!", Tone::Dim),
        _ => return None,
    };
    Some(Span::styled(marks, tone.bold(theme)))
}

/// A ticket's card: its ID, its priority, its title, and when it was done
/// (then the tab still open on it), else the tab working on it, else its
/// project and estimate.
fn ticket_face(item: &Item, m: &Mission, theme: &Theme) -> Face {
    let d = &item.data;
    let done = item.group.as_deref() == Some("Done");
    let tab = d["tab"]
        .as_u64()
        .and_then(|n| m.snap.tabs.iter().find(|t| t.index as u64 == n));
    let meta = match tab {
        _ if done => {
            let mut words = vec![Span::styled(
                week_words(item, true, m.snap.now_secs),
                fg(theme.faint),
            )];
            if let Some(t) = tab {
                words.push(Span::styled(" · ", fg(theme.faint)));
                words.extend(tab_words(t, m, theme));
            }
            words
        }
        Some(t) => tab_words(t, m, theme),
        None => vec![Span::styled(
            [
                d["project"].as_str().unwrap_or("").to_string(),
                estimate(d).unwrap_or_default(),
            ]
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" · "),
            fg(theme.dim),
        )],
    };
    let label = d["ticket"].as_str().unwrap_or("").to_string();
    let title = d["title"].as_str().map(str::to_string).unwrap_or_else(|| {
        item.title
            .strip_prefix(&label)
            .unwrap_or(&item.title)
            .trim()
            .to_string()
    });
    Face {
        label,
        right: priority_marks(item, theme).into_iter().collect(),
        title,
        meta,
        done,
    }
}

/// A ticket's estimate, `2 pts`.
fn estimate(d: &serde_json::Value) -> Option<String> {
    let n = d["estimate"].as_f64()?;
    let n = if n.fract() == 0.0 {
        format!("{}", n as i64)
    } else {
        n.to_string()
    };
    Some(format!("{n} {}", if n == "1" { "pt" } else { "pts" }))
}

/// What a card in the week's row says: when, and who merged the PR or how
/// the ticket was closed; a done ticket's card says when alone.
fn week_words(item: &Item, tickets: bool, now_secs: i64) -> String {
    let when = item
        .time
        .map(|ms| when::ago(Some(ms.div_euclid(1000)), now_secs, Said::Ago))
        .unwrap_or_default();
    let who = if !tickets {
        item.data["mergedBy"].as_str().unwrap_or("").to_string()
    } else if item.group.as_deref() == Some("Closed") {
        item.data["state"].as_str().unwrap_or("").to_lowercase()
    } else {
        String::new()
    };
    [when, who]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" · ")
}

/// The chosen PR's description, as the board draws it beside the columns:
/// its number and title bold, a dim line of its author, commits, lines
/// changed and checks, a rule, then its body through Markdown.
fn pr_about(item: &Item, side_w: usize, theme: &Theme, images: Option<&Images>) -> About {
    let inner = side_w.saturating_sub(3);
    let head = kit::pane(&item.title, pr_facts(item, theme), inner, theme);
    with_description(
        head,
        item.data["body"].as_str().unwrap_or(""),
        crate::views::pr::PLACE,
        inner,
        theme,
        images,
    )
}

fn pr_facts(item: &Item, theme: &Theme) -> Vec<Span<'static>> {
    let d = &item.data;
    let mut facts: Vec<String> = Vec::new();
    if let Some(a) = d["author"].as_str().filter(|a| !a.is_empty()) {
        facts.push(a.to_string());
    }
    if let Some(n) = d["commits"].as_u64() {
        facts.push(format!("{n} commit{}", if n == 1 { "" } else { "s" }));
    }
    if let (Some(a), Some(r)) = (d["additions"].as_u64(), d["deletions"].as_u64()) {
        facts.push(format!("+{a} −{r}"));
    }
    let mut fact_line = vec![Span::styled(facts.join(" · "), fg(theme.dim))];
    if let Some(mark) = checks_mark(item) {
        if !facts.is_empty() {
            fact_line.push(Span::styled(" · ", fg(theme.dim)));
        }
        fact_line.push(kit::mark(mark, 0, theme));
        fact_line.push(Span::styled(" checks", fg(theme.dim)));
    }
    // Landing, the way it lands by and when it is done there (board 195).
    if let Some(way) = d["way"].as_str().and_then(Way::parse) {
        let done = way.facts()[1].1;
        let mut named = vec![Span::styled(
            way.label().to_string(),
            Tone::Landing.style(theme),
        )];
        named.push(Span::styled(format!(" · done when {done}"), fg(theme.dim)));
        if !fact_line.iter().all(|s| s.content.is_empty()) {
            named.push(Span::styled(" · ", fg(theme.dim)));
        }
        named.extend(fact_line);
        fact_line = named;
    }
    fact_line
}

/// The chosen ticket's description beside the board: its ID and title
/// bold, a dim line of its state, priority, project, estimate and
/// assignee, a rule, then its description through Markdown.
fn ticket_about(item: &Item, side_w: usize, theme: &Theme, images: Option<&Images>) -> About {
    let inner = side_w.saturating_sub(3);
    let head = kit::pane(&item.title, ticket_facts(item, theme), inner, theme);
    with_description(
        head,
        item.data["description"].as_str().unwrap_or(""),
        crate::views::ticket::PLACE,
        inner,
        theme,
        images,
    )
}

fn ticket_facts(item: &Item, theme: &Theme) -> Vec<Span<'static>> {
    let d = &item.data;
    let dim = |s: String| Span::styled(s, fg(theme.dim));
    let mut facts = vec![dim(d["state"].as_str().unwrap_or("").to_string())];
    if let Some(marks) = priority_marks(item, theme) {
        let label = d["priorityLabel"].as_str().unwrap_or("");
        facts.push(dim(" · ".into()));
        facts.push(Span::styled(
            format!("{} {label}", marks.content),
            marks.style,
        ));
    } else if d["priority"].as_u64() == Some(4) {
        facts.push(dim(" · Low".into()));
    }
    let rest: Vec<String> = [
        d["project"].as_str().unwrap_or("").to_string(),
        estimate(d).unwrap_or_default(),
        "you".to_string(),
    ]
    .into_iter()
    .filter(|s| !s.is_empty())
    .collect();
    facts.push(dim(format!(" · {}", rest.join(" · "))));
    facts
}

/// h and l on a board: the next column with items in it, at the same row
/// as far as it reaches; the last group a row under the columns, where h
/// and l go from card to card, h from its first card to the columns.
fn columns_step(m: &Mission, view: &View, by: isize) -> isize {
    let Some(columns) = view.columns() else {
        return m.cursor;
    };
    let counts: Vec<usize> = columns
        .iter()
        .map(|c| {
            view.data
                .items
                .iter()
                .filter(|i| i.group.as_deref() == Some(c))
                .count()
        })
        .collect();
    let starts: Vec<usize> = counts
        .iter()
        .scan(0, |sum, n| {
            let at = *sum;
            *sum += n;
            Some(at)
        })
        .collect();
    let cursor = m.cursor.max(0) as usize;
    let Some(at) = (0..columns.len())
        .rev()
        .find(|&i| cursor >= starts[i] && counts[i] > 0)
    else {
        return m.cursor;
    };
    let row = cursor - starts[at];
    // The PR and ticket boards draw their last group as a row
    // under the columns, where h and l go from card to card, h from its
    // first card to the columns.
    let in_week_row = at == columns.len() - 1;
    if in_week_row {
        let next = row as isize + by;
        if next >= 0 && (next as usize) < counts[at] {
            return m.cursor + by;
        }
        if by > 0 {
            return m.cursor;
        }
    }
    // A column its cell leaves out (a board's week row in a short cell) is
    // passed over as an empty one.
    let shown = |c: usize| {
        (starts[c]..starts[c] + counts[c]).any(|i| {
            view.data
                .items
                .get(i)
                .is_some_and(|item| !m.passes_over(item))
        })
    };
    let mut i = at as isize + by;
    while i >= 0 && (i as usize) < columns.len() {
        let c = i as usize;
        if counts[c] > 0 && shown(c) {
            return (starts[c] + row.min(counts[c] - 1)) as isize;
        }
        i += by;
    }
    m.cursor
}

/// A board's items its cell among several views leaves out: all of them
/// with no room for a card, and the week row's without room for it.
fn hidden_in_cell(view: &View, item: &Item, rows: usize) -> bool {
    if !cards_fit(rows) {
        return true;
    }
    !week_row_fits(rows)
        && view
            .columns()
            .and_then(|c| c.last())
            .is_some_and(|week| item.group.as_deref() == Some(*week))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::render::tests::{list_view, mission, tab, texts};
    use crate::mission::render::{description_beside, hints, key_footer};
    use crate::mux::input::{Key, KeyCode, Mods};
    use crate::sidebar::model::tests::rules;
    use ratatui::style::Modifier;

    #[test]
    fn the_description_beside_a_board_draws_a_ready_diagram_as_a_picture_cut_at_its_bottom() {
        let body = "Why\n\n```mermaid\nflowchart LR\n  A[Login] --> B[Token]\n```\n\nAfter it.";
        let item = Item::new("1", "#1 PR 1")
            .group("In review")
            .data(serde_json::json!({ "pr": { "number": 1 }, "author": "ana", "body": body }));
        let mut m = mission(
            vec![],
            vec![list_view(
                crate::mission::board_view::PRS,
                "PRs",
                vec![item],
            )],
        );
        m.view = 1;
        m.cursor = 0;
        m.size = (160, 20);
        let columns = crate::sources::prboard::COLUMNS;
        let draw = |m: &Mission| {
            let (mut lines, mut hits) = (Vec::new(), Vec::new());
            let view = &m.snap.views[0];
            let pictures = board_cards(
                view,
                columns,
                160,
                20,
                m,
                &Theme::DARK,
                2,
                &mut lines,
                &mut hits,
            );
            (texts(&lines), pictures)
        };
        // Nothing ready, or a client that draws no images: its text drawing.
        let (text, pictures) = draw(&m);
        assert!(pictures.is_empty());
        assert!(text.iter().any(|l| l.contains("Login")), "{text:?}");

        let (found, place) = description_beside(&m).expect("the pane is shown");
        let source = super::super::diagrams::sources(found, place).remove(0);
        let key = crate::views::markdown::Wanted::Diagram(source).key();
        let image = std::sync::Arc::new(image::RgbaImage::new(400, 800));
        let ready = super::super::diagrams::Ready {
            content: crate::ui::images::picture_key(&image),
            image,
        };
        m.snap.diagrams.insert(key.clone(), ready);
        let (text, pictures) = draw(&m);
        assert!(pictures.is_empty(), "ready, but the client draws no images");
        assert!(text.iter().any(|l| l.contains("Login")), "{text:?}");

        // Ready on a client that draws them: the rows its picture takes at
        // the pane's width, blank, and no text drawing.
        m.snap.cell = Some((8, 16));
        let (text, pictures) = draw(&m);
        assert!(!text.iter().any(|l| l.contains("Login")), "{text:?}");
        let [picture] = &pictures[..] else {
            panic!("one picture: {pictures:?}");
        };
        assert_eq!(picture.key, key);
        assert!(picture.id >= crate::ui::images::SERVER_IDS);
        assert_eq!((picture.cols, picture.rows), (47, 47), "the pane's width");
        // Under the head and "Why", inside the pane right of the rule, on
        // the screen's rows, and cut where the pane ends.
        let why = text.iter().position(|l| l.contains("│ Why")).unwrap();
        assert_eq!(picture.y as usize, 2 + why + 2);
        assert_eq!(picture.x as usize, 160 - SIDE_W + 2);
        assert_eq!(picture.shown as usize, 20 - (why + 2));
        assert!(
            !text.iter().any(|l| l.contains("After it.")),
            "cut: {text:?}"
        );

        // On a narrower screen the pane goes under the board, so its
        // diagrams are still asked for.
        m.size = (120, 20);
        assert!(description_beside(&m).is_some());
    }

    #[test]
    fn the_pr_board_s_landing_column_says_where_each_pr_is_in_its_way() {
        let item = |n: u32, landing: &str, way: &str| {
            Item::new(n.to_string(), format!("#{n} PR {n}"))
                .group(crate::sources::prboard::LANDING)
                .data(serde_json::json!({
                    "pr": { "number": n }, "checks": "success",
                    "landing": landing, "way": way, "body": "",
                }))
        };
        let items = vec![
            item(2040, "train 3 · CI 6m", "switchboard-queue"),
            item(208, "GitHub's · 3rd", "github-queue"),
        ];
        let mut m = mission(
            Vec::new(),
            vec![list_view(crate::mission::board_view::PRS, "PRs", items)],
        );
        m.view = 1;
        m.cursor = 1;
        let mut lines = Vec::new();
        let mut hits = Vec::new();
        board_cards(
            &m.snap.views[0],
            crate::sources::prboard::COLUMNS,
            200,
            24,
            &m,
            &Theme::DARK,
            0,
            &mut lines,
            &mut hits,
        );
        let text = texts(&lines);
        assert!(text[0].contains("LANDING 2"), "{}", text[0]);
        for words in ["train 3 · CI 6m", "GitHub's · 3rd"] {
            assert!(text.iter().any(|l| l.contains(words)), "{words}: {text:#?}");
        }
        // The pane names the chosen PR's way and when it is done there.
        assert!(
            text.iter()
                .any(|l| l.contains("GitHub's merge queue · done when GitHub merges")),
            "{text:#?}"
        );
    }

    #[test]
    fn the_pr_board_names_reviewers_or_the_tab_and_shows_the_chosen_pr_beside_it() {
        let item = |n: u32, column: &str, reviewers: &str| {
            Item::new(n.to_string(), format!("#{n} PR {n}"))
                .group(column)
                .data(serde_json::json!({
                    "pr": { "number": n }, "checks": "success", "meta": "w",
                    "reviewers": reviewers, "author": "ana", "commits": 3,
                    "additions": 214, "deletions": 88,
                    "body": "## Summary\nLay the **Settings** view out in two columns.",
                }))
        };
        let items = vec![
            item(1, "In review", "sam, ben"),
            item(2, "Changes asked", "ben"),
        ];
        let mut working = tab(3, "settings");
        working.pr = Some(1);
        let mut m = mission(
            vec![working],
            vec![list_view(crate::mission::board_view::PRS, "PRs", items)],
        );
        m.view = 1;
        m.cursor = 1;
        let columns = crate::sources::prboard::COLUMNS;
        let mut lines = Vec::new();
        let mut hits = Vec::new();
        let view = &m.snap.views[0];
        board_cards(
            view,
            columns,
            160,
            20,
            &m,
            &Theme::DARK,
            0,
            &mut lines,
            &mut hits,
        );
        let text = texts(&lines);
        assert!(text[0].contains("CHANGES ASKED"), "{}", text[0]);
        assert!(text[4].contains("│ tab 3 · "), "{}", text[4]);
        assert!(text[4].contains("│ ben"), "the reviewers: {}", text[4]);
        assert!(text[0].contains("│ #2 PR 2"), "{}", text[0]);
        assert!(
            text[1].contains("ana · 3 commits · +214 −88 · ✓ checks"),
            "{}",
            text[1]
        );
        assert!(
            text[3].contains("│ Summary") && text[5].contains("Lay the Settings"),
            "the body through Markdown: {text:?}"
        );
        let bold_word = lines[5]
            .spans
            .iter()
            .find(|s| s.content.contains("Settings"))
            .unwrap();
        assert!(bold_word.style.add_modifier.contains(Modifier::BOLD));
        let light = pr_about(&m.snap.views[0].data.items[1], 50, &Theme::LIGHT, None);
        let plain = light
            .lines
            .iter()
            .flatten()
            .find(|s| s.content.contains("Lay the"))
            .unwrap();
        assert_eq!(plain.style.fg, Some(Theme::LIGHT.text), "the theme's text");
        let (narrow, _) = {
            let mut l = Vec::new();
            let mut h = Vec::new();
            board_cards(view, columns, 120, 20, &m, &Theme::DARK, 0, &mut l, &mut h);
            (texts(&l), h)
        };
        // Narrower, the pane is under the board, after a rule.
        assert!(!narrow[0].contains("#2 PR 2"), "{}", narrow[0]);
        let under = narrow
            .iter()
            .position(|l| l.starts_with("#2 PR 2"))
            .unwrap_or_else(|| panic!("{narrow:#?}"));
        assert!(narrow[under - 1].starts_with("───"), "{narrow:#?}");
        assert!(narrow[..under].iter().any(|l| l.contains("╭ #2")));
        // On a wide screen the pane keeps its share of it: 50 of 160 is 75
        // of 240, its rule at the board's right.
        let mut l = Vec::new();
        let mut h = Vec::new();
        board_cards(view, columns, 240, 20, &m, &Theme::DARK, 0, &mut l, &mut h);
        let wide = texts(&l);
        assert_eq!(
            wide[0].chars().position(|c| c == '│'),
            Some(240 - 75),
            "{}",
            wide[0]
        );
    }

    #[test]
    fn a_resized_pane_lays_the_description_out_at_its_width_with_an_edge_to_drag() {
        let body = "word ".repeat(40);
        let items = vec![
            Item::new("1", "ABC-7 Fix it")
                .group("Todo")
                .data(serde_json::json!({ "identifier": "ABC-7", "description": body })),
        ];
        let mut m = mission(
            Vec::new(),
            vec![list_view(
                crate::mission::board_view::TICKETS,
                "Tickets",
                items,
            )],
        );
        m.snap.side_keys = "C-M-S-h C-M-S-l".into();
        m.view = 1;
        m.cursor = 0;
        let columns = crate::sources::tickets::COLUMNS;
        let drawn = |m: &Mission| {
            let mut l = Vec::new();
            let mut h = Vec::new();
            board_cards(
                &m.snap.views[0],
                columns,
                160,
                20,
                m,
                &Theme::DARK,
                0,
                &mut l,
                &mut h,
            );
            (texts(&l), h)
        };
        let (text, hits) = drawn(&m);
        assert_eq!(
            text[0].chars().position(|c| c == '│'),
            Some(110),
            "{}",
            text[0]
        );
        m.side_widths.insert("tickets".into(), 70);
        let (wide, hits_wide) = drawn(&m);
        assert_eq!(
            wide[0].chars().position(|c| c == '│'),
            Some(90),
            "{}",
            wide[0]
        );
        let words = |text: &[String]| {
            text.iter()
                .filter_map(|l| l.split_once('│').map(|(_, r)| r.matches("word").count()))
                .max()
                .unwrap_or(0)
        };
        assert!(words(&wide) > words(&text), "laid out wider: {wide:#?}");
        assert!(
            hits.iter()
                .any(|h| h.spot == Spot::SideEdge(50) && h.x0 == 110)
        );
        assert!(
            hits_wide
                .iter()
                .any(|h| h.spot == Spot::SideEdge(70) && h.x0 == 90)
        );
        let footer = hints(&m, m.current(), true, true);
        assert!(
            footer.contains(&("C-M-S-h C-M-S-l".to_string(), "width".to_string())),
            "{footer:?}"
        );
        // Keys bound whole, each a control of its own that presses it.
        let pressed = |m: &Mission| -> Vec<String> {
            let mut keys = Vec::new();
            key_footer(
                &hints(m, m.current(), true, true),
                m,
                &Theme::DARK,
                (0, 200),
                &mut keys,
            );
            keys.iter()
                .filter_map(|h| match h.spot {
                    Spot::Key(k) => Some(k.notation()),
                    _ => None,
                })
                .collect()
        };
        let defaults = pressed(&m);
        assert!(
            defaults.contains(&"C-M-S-h".to_string()) && defaults.contains(&"C-M-S-l".to_string()),
            "{defaults:?}"
        );
        m.snap.side_keys = "C-h C-l".into();
        let ctrl = pressed(&m);
        assert!(
            ctrl.contains(&"C-h".to_string()) && ctrl.contains(&"C-l".to_string()),
            "{ctrl:?}"
        );
        m.snap.side_keys = "C-h".into();
        assert!(pressed(&m).contains(&"C-h".to_string()), "one bound alone");
        m.snap.side_keys = "M-h M-l".into();
        let pressed = pressed(&m);
        assert!(
            pressed.contains(&"M-h".to_string()) && pressed.contains(&"M-l".to_string()),
            "{pressed:?}"
        );
        assert_eq!(
            pressed.iter().filter(|k| *k == "h").count(),
            1,
            "h once, for moving: {pressed:?}"
        );
        // With several views shown, the focused one's pane too.
        m.grid = Some(super::super::grid::Grid::new(Default::default()));
        let footer = hints(&m, m.current(), true, true);
        assert!(footer.iter().any(|(_, w)| w == "width"), "{footer:?}");
        m.grid = None;
        let footer = hints(&m, m.current(), true, false);
        assert!(
            !footer.iter().any(|(_, w)| w == "width"),
            "no pane beside: {footer:?}"
        );
    }

    #[test]
    fn a_pr_card_names_the_tab_on_its_number_in_its_own_repository() {
        let card = |repo: &str| {
            Item::new(repo.to_string(), "#42 Fix it".to_string())
                .group("In review")
                .data(serde_json::json!({
                    "pr": { "number": 42, "repo": repo }, "reviewers": "sam",
                }))
        };
        let meta = |tabs: Vec<TabModel>, repo: &str| {
            let m = mission(tabs, vec![]);
            let face = pr_face(&card(repo), &m, &Theme::DARK);
            face.meta
                .iter()
                .map(|s| s.content.as_ref())
                .collect::<String>()
        };
        let mut app = tab(1, "app");
        app.pr = Some(42);
        app.pr_repo = Some("acme/app".to_string());
        assert!(meta(vec![app.clone()], "acme/app").starts_with("tab 1"));
        assert_eq!(meta(vec![app.clone()], "acme/web"), "sam");
        let mut web = tab(2, "web");
        web.pr = Some(42);
        web.repo = Some("Acme/Web".to_string());
        assert!(meta(vec![app, web.clone()], "acme/web").starts_with("tab 2"));
        web.repo = None;
        assert_eq!(
            meta(vec![web.clone()], "acme/web"),
            "sam",
            "a tab with no repository takes no repository's card"
        );
        assert!(
            meta(vec![web], "").starts_with("tab 2"),
            "a card with no repository matches by number"
        );
    }

    #[test]
    fn the_pr_and_ticket_boards_draw_the_kit_s_cards_at_any_width() {
        let pr = Item::new("1", "#1 Fix the menu")
            .group("In review")
            .data(serde_json::json!({ "pr": { "number": 1 }, "checks": "success", "meta": "w" }));
        let ticket = Item::new("AB-1", "AB-1 Fix the menu")
            .group("Todo")
            .data(serde_json::json!({
                "ticket": "AB-1", "priority": 1, "title": "Fix the menu", "state": "Todo",
                "project": "Web app",
            }));
        for (id, title, item, columns, head, edge) in [
            (
                crate::mission::board_view::PRS,
                "PRs",
                pr,
                crate::sources::prboard::COLUMNS,
                "IN REVIEW 1",
                "╭ #1  ",
            ),
            (
                crate::mission::board_view::TICKETS,
                "Tickets",
                ticket,
                crate::sources::tickets::COLUMNS,
                "TODO 1",
                "╭ AB-1  ",
            ),
        ] {
            let mut m = mission(Vec::new(), vec![list_view(id, title, vec![item])]);
            m.view = 1;
            m.cursor = 0;
            for cols in [120, 160, 240] {
                let (mut lines, mut hits) = (Vec::new(), Vec::new());
                board_cards(
                    &m.snap.views[0],
                    columns,
                    cols,
                    20,
                    &m,
                    &Theme::DARK,
                    0,
                    &mut lines,
                    &mut hits,
                );
                let text = texts(&lines);
                // The same anatomy at every width: the head, a blank row,
                // the card's top edge, its title on one line, its fact
                // line, its bottom edge, and no open card's bar.
                assert!(text[0].contains(head), "{title} at {cols}: {text:#?}");
                assert!(
                    text[2].starts_with(edge) || text[2].contains(&format!(" {edge}")),
                    "{title} at {cols}: {text:#?}"
                );
                let x = text[2].find(edge).unwrap();
                let at = text[2][..x].chars().count();
                let rest = |row: usize| text[row].chars().skip(at).collect::<String>();
                assert!(
                    rest(3).starts_with("│ Fix the menu"),
                    "{title} at {cols}: {text:#?}"
                );
                assert!(rest(4).starts_with("│ "), "{title} at {cols}: {text:#?}");
                assert!(!rest(4).starts_with("│  "), "{title} at {cols}: {text:#?}");
                assert!(rest(5).starts_with("╰─"), "{title} at {cols}: {text:#?}");
                assert!(!text.iter().any(|l| l.contains('▎')), "{title} at {cols}");
                let edge = lines[2]
                    .spans
                    .iter()
                    .find(|s| s.content == "╭")
                    .unwrap_or_else(|| panic!("{title} at {cols}: {text:#?}"));
                assert_eq!(
                    edge.style.fg,
                    Some(Tone::Accent.fg(&Theme::DARK)),
                    "{title} at {cols}: the chosen card's edge"
                );
                // Under 140 columns the chosen card's pane is under the
                // board, beside it from there.
                let beside = text[0].contains(" │ ");
                assert_eq!(beside, cols >= SIDE_AT, "{title} at {cols}: {text:#?}");
            }
        }
    }

    #[test]
    fn the_ticket_board_draws_each_ticket_as_a_card_and_the_chosen_one_beside_it() {
        let ticket = |id: &str, column: &str, priority: u64, extra: serde_json::Value| {
            let mut data = serde_json::json!({
                "ticket": id, "priority": priority, "priorityLabel": "Urgent",
                "title": format!("Fix the RSVP menu of {id}"), "state": column,
                "project": "Web app", "estimate": 2.0,
                "description": "The menu closes on a refresh.\n\n## Steps\n1. Open the menu",
            });
            for (k, v) in extra.as_object().unwrap() {
                data[k] = v.clone();
            }
            let mut i = Item::new(id, format!("{id} Fix the RSVP menu of {id}"))
                .group(column)
                .data(data);
            i.time = Some((rules().now_secs() - 3 * 86_400) * 1000);
            i
        };
        let items = vec![
            ticket("AB-1", "Todo", 1, serde_json::json!({})),
            ticket("AB-2", "In progress", 2, serde_json::json!({ "tab": 4 })),
            ticket("AB-3", "Done", 5, serde_json::json!({ "tab": 4 })),
            ticket(
                "AB-4",
                "Closed",
                5,
                serde_json::json!({ "state": "Duplicate" }),
            ),
        ];
        let mut m = mission(
            vec![tab(4, "AB-2")],
            vec![list_view(
                crate::mission::board_view::TICKETS,
                "Tickets",
                items,
            )],
        );
        m.view = 1;
        m.cursor = 0;
        let columns = crate::sources::tickets::COLUMNS;
        let (mut lines, mut hits) = (Vec::new(), Vec::new());
        board_cards(
            &m.snap.views[0],
            columns,
            160,
            24,
            &m,
            &Theme::DARK,
            0,
            &mut lines,
            &mut hits,
        );
        let text = texts(&lines);
        assert!(
            text[0].contains("TODO") && text[0].contains("DONE") && !text[0].contains("CLOSED"),
            "{}",
            text[0]
        );
        assert!(
            text[2].contains("╭ AB-1  ") && text[2].contains(" !!!  ╮"),
            "{}",
            text[2]
        );
        assert!(text[2].contains(" !! ─╮"), "high: {}", text[2]);
        assert!(text[3].contains("│ Fix the RSVP menu"), "{}", text[3]);
        assert!(text[5].contains("│ Web app · 2 pts"), "{}", text[5]);
        assert!(text[5].contains("│ tab 4 · "), "{}", text[5]);
        assert!(text[3].contains("nothing here"), "{}", text[3]);
        assert!(
            text[5].contains("│ 3d ago"),
            "a done one says when: {}",
            text[5]
        );
        assert!(
            lines[3].spans.iter().any(|s| s.content.contains("Fix")
                && s.style.add_modifier.contains(Modifier::CROSSED_OUT)),
            "a done one struck through"
        );
        // The chosen ticket beside the board, its description through
        // Markdown.
        assert!(text[0].contains("│ AB-1 Fix the RSVP menu"), "{}", text[0]);
        assert!(
            text[1].contains("Todo · !!! Urgent · Web app · 2 pts · you"),
            "{}",
            text[1]
        );
        assert!(
            text[3].contains("│ The menu closes on a refresh."),
            "{text:?}"
        );
        assert!(text.iter().any(|l| l.contains("│ Steps")), "{text:?}");
        let low = ticket("AB-5", "Todo", 4, serde_json::json!({}));
        let pane: Vec<String> = ticket_about(&low, 50, &Theme::DARK, None)
            .lines
            .iter()
            .map(|l| l.iter().map(|s| s.content.as_ref()).collect())
            .collect();
        assert!(pane[1].contains("Todo · Low · Web app"), "{}", pane[1]);
        // The ticket canceled this week, faint in the row under the columns.
        let label = text
            .iter()
            .position(|l| l.contains("CLOSED THIS WEEK"))
            .unwrap();
        assert!(text[label - 1].contains("┄"), "{}", text[label - 1]);
        assert!(text[label + 2].contains("╭ AB-4"), "{}", text[label + 2]);
        assert!(
            text[label + 5].contains("│ 3d ago · duplicate"),
            "{}",
            text[label + 5]
        );
        assert!(
            hits.iter()
                .any(|h| h.spot == Spot::Index(3) && usize::from(h.y) == label + 2)
        );
    }

    #[test]
    fn the_prs_merged_this_week_are_a_row_under_the_columns() {
        let item = |n: u32, column: &str| {
            let mut i = Item::new(n.to_string(), format!("#{n} PR {n}"))
                .group(column)
                .data(serde_json::json!({ "pr": { "number": n }, "mergedBy": "ana" }));
            i.time = Some((rules().now_secs() - 86_400) * 1000);
            i
        };
        let items = vec![item(1, "In review"), item(2, "Merged"), item(3, "Merged")];
        let mut m = mission(
            Vec::new(),
            vec![list_view(crate::mission::board_view::PRS, "PRs", items)],
        );
        m.cursor = 2;
        let columns = crate::sources::prboard::COLUMNS;
        let (mut lines, mut hits) = (Vec::new(), Vec::new());
        board_cards(
            &m.snap.views[0],
            columns,
            100,
            24,
            &m,
            &Theme::DARK,
            0,
            &mut lines,
            &mut hits,
        );
        let text = texts(&lines);
        assert!(!text[0].contains("MERGED"), "not a column: {}", text[0]);
        let label = text
            .iter()
            .position(|l| l.contains("MERGED THIS WEEK"))
            .unwrap();
        assert!(text[label].trim_end().ends_with('2'), "{}", text[label]);
        assert!(
            text[label + 2].contains("╭ #2") && text[label + 2].contains("╭ #3"),
            "{}",
            text[label + 2]
        );
        assert!(
            text[label + 4].contains("│ 1d ago · ana"),
            "{}",
            text[label + 4]
        );
        let edge = lines[label + 2]
            .spans
            .iter()
            .filter(|s| s.content == "╭")
            .nth(1)
            .unwrap();
        assert_eq!(
            edge.style.fg,
            Some(Tone::Accent.fg(&Theme::DARK)),
            "the chosen one in the row"
        );
        // On a screen under 140 columns the chosen one's pane is under the
        // row, after a rule.
        assert!(text[label + 6].starts_with("───"), "{text:#?}");
        assert!(text[label + 7].starts_with("#3 PR 3"), "{text:#?}");
    }

    #[test]
    fn a_narrow_pr_board_shows_the_chosen_pr_s_column() {
        let item = |n: u32, column: &str| {
            Item::new(n.to_string(), format!("#{n} PR {n}"))
                .group(column)
                .data(serde_json::json!({ "pr": { "number": n } }))
        };
        let columns = crate::sources::prboard::COLUMNS;
        let last = columns[columns.len() - 2];
        let items = vec![item(1, columns[0]), item(2, last)];
        let mut m = mission(
            Vec::new(),
            vec![list_view(crate::mission::board_view::PRS, "PRs", items)],
        );
        let draw = |m: &Mission| {
            let (mut l, mut h) = (Vec::new(), Vec::new());
            board_cards(
                &m.snap.views[0],
                columns,
                55,
                20,
                m,
                &Theme::DARK,
                0,
                &mut l,
                &mut h,
            );
            (texts(&l), h)
        };
        // 55 columns hold three of the five 16 wide. The first PR chosen:
        // the columns from the first, the two others counted at the right.
        m.cursor = 0;
        let (text, hits) = draw(&m);
        assert!(text[0].ends_with("2 more ›"), "{}", text[0]);
        assert!(!text[0].contains("‹"), "{}", text[0]);
        assert!(
            text[1].starts_with(&columns[0].to_uppercase()) && !text[1].contains("LANDING"),
            "{}",
            text[1]
        );
        let right = Key::new(KeyCode::Right, Mods::NONE);
        assert!(
            hits.iter()
                .any(|h| h.spot == Spot::Key(right) && h.y == 0 && usize::from(h.x1) == 54),
            "the marker is a click: {hits:?}"
        );
        // The last column's PR chosen: its column in sight with its
        // neighbors, its card drawn and clickable inside the board, the
        // rest counted at the left.
        m.cursor = 1;
        let (text, hits) = draw(&m);
        assert!(text[0].starts_with("‹ 2 more"), "{}", text[0]);
        assert!(!text[0].contains("›"), "{}", text[0]);
        assert!(text[1].contains("LANDING 1"), "{}", text[1]);
        assert!(text.iter().any(|l| l.contains("╭ #2")), "{text:?}");
        assert!(
            hits.iter()
                .any(|h| h.spot == Spot::Index(1) && usize::from(h.x1) < 55),
            "{hits:?}"
        );
        let left = Key::new(KeyCode::Left, Mods::NONE);
        assert!(hits.iter().any(|h| h.spot == Spot::Key(left) && h.y == 0));
        // Lit under the mouse.
        m.hover = Some(Spot::Key(left));
        let (mut l, mut h) = (Vec::new(), Vec::new());
        board_cards(
            &m.snap.views[0],
            columns,
            55,
            20,
            &m,
            &Theme::DARK,
            0,
            &mut l,
            &mut h,
        );
        assert!(
            l[0].spans[0]
                .style
                .add_modifier
                .contains(Modifier::REVERSED)
        );
    }
}

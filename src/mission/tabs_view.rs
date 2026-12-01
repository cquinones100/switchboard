//! The Tabs view, mission control's first: every tab as a card under the
//! sidebar's groups (UX 2.0 board 3), what needs you and what works as
//! cards and the rest on a shelf of lines under them, a card's question
//! answerable from it, its screen shown in its place. It has no `ViewId`:
//! mission control's place 0, drawn and walked here, its cards' menus each
//! tab's own (`choices::tab_choices`).

use std::sync::LazyLock;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::Span;

use super::render::*;
use super::{HitBox, Mission, Spot};
use crate::sidebar::model::{self, Rules, TabModel, TabState};
use crate::sidebar::render::Line;
use crate::sidebar::text::{self, Badge, width};
use crate::ui::Theme;
use crate::ui::kit::{self, Col, Mark, Tone};
use crate::ui::when::{self, Said};
use regex::Regex;

// ── The grid of cards ───────────────────────────────────────────────────────

/// A stage's box on a shelf: its stage, its cards (places in `Grid::order`),
/// how many across and how many rows of them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub stage: model::Stage,
    pub count: usize,
    pub cards: Vec<usize>,
    pub across: usize,
    pub rows: usize,
}

/// A row of stage boxes, as tall as its tallest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Shelf {
    pub rows: usize,
    pub blocks: Vec<Block>,
}

/// The tabs laid out in stages: their order (indices into the tabs given),
/// the shelves, and the rows of cards the keys move through, each a
/// shelf's row, every box taking part in each, a shorter box's card
/// spanning the rows its height covers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Grid {
    pub order: Vec<usize>,
    pub shelves: Vec<Shelf>,
    pub rows: Vec<Vec<usize>>,
}

/// A link in a card as the few words that name it: a Markdown link as its
/// text, a ticket's or PR's address as its ID or number, any other address
/// as its host, since a card is too narrow for addresses.
pub fn unlinked(text: &str) -> String {
    static MD: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\[([^\]\n]+)\]\(<?[^)\s>]+>?\)").expect("a regex"));
    static ANGLED: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"<(https?://[^>\s]+)>").expect("a regex"));
    static BARE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r#"https?://[^\s)>\]]*[^\s)>\].,;:!?'"]"#).expect("a regex"));
    let text = MD.replace_all(text, "$1");
    let text = ANGLED.replace_all(&text, |c: &regex::Captures| short_url(&c[1]));
    BARE.replace_all(&text, |c: &regex::Captures| short_url(&c[0]))
        .into_owned()
}

pub(crate) fn short_url(url: &str) -> String {
    static TICKET: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"linear\.app/[^/]+/issue/([A-Za-z][A-Za-z0-9]*-\d+)").expect("a regex")
    });
    static PR: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"github\.com/[^/]+/[^/]+/(?:pull|issues)/(\d+)").expect("a regex")
    });
    static HOST: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"^https?://(?:www\.)?([^/?#]+)").expect("a regex"));
    if let Some(m) = TICKET.captures(url) {
        return m[1].to_uppercase();
    }
    if let Some(m) = PR.captures(url) {
        return format!("#{}", &m[1]);
    }
    HOST.captures(url)
        .map_or_else(|| url.to_string(), |m| m[1].to_string())
}

// ── UX 2.0's Tabs: cards grouped as the sidebar, then the shelf (board 3) ──

/// A card's least width, and the most rows one takes: each is
/// as tall as what it holds, up to this. A request counts as shown whole
/// (`ask_fits`) only when its kind, its words, a row clear and its options
/// with their descriptions fit the rows this leaves inside (`ASK_ROWS`):
/// less the card's edges, the row clear under the top one, the foot and
/// the row over it.
pub const CARD_W: usize = 40;
pub(crate) const CARD_H: usize = 20;
/// The columns between two cards side by side.
pub(crate) const CARD_GAP: usize = 2;
/// The most cards side by side, however wide the screen.
pub(crate) const MOST_ACROSS: usize = 4;
/// The longest name a shelf line shows.
pub(crate) const SHELF_NAME: usize = 26;

/// The group of cards a stage's tabs are drawn in (board 3): Needs you
/// (a finished tab's and a flagged one's too, after the rest), and Working, which the stages of work under way
/// without you (a monitor, a review loop, a CI loop, queue-and-clean) are
/// part of here; `None` for a stage whose tabs are lines on the shelf
/// under the cards.
pub(crate) fn card_group(stage: model::Stage) -> Option<model::Stage> {
    use model::Stage;
    match stage {
        Stage::Needs | Stage::Flagged => Some(Stage::Needs),
        Stage::Working | Stage::Monitoring | Stage::Review | Stage::Ci | Stage::Queue => {
            Some(Stage::Working)
        }
        _ => None,
    }
}

/// Whether a stage's tabs are lines on the shelf under the cards rather
/// than cards.
pub(crate) fn on_shelf(stage: model::Stage) -> bool {
    card_group(stage).is_none()
}

/// The group of cards a tab in `stage` is drawn in: its stage's, and
/// Working for one whose Claude is at work while its build fails, which
/// the sidebar keeps under Build failing; `None` for a line on the shelf.
/// A tab landing, queued, testing a deploy or merged is a line there
/// whatever its Claude is doing, as board 3 draws a landing one.
pub(crate) fn card_group_of(tab: &TabModel, stage: model::Stage) -> Option<model::Stage> {
    card_group(stage).or_else(|| {
        (stage == model::Stage::Failing && tab.state.busy()).then_some(model::Stage::Working)
    })
}

/// Whether a tab is a line on the shelf rather than a card.
pub fn on_shelf_tab(tab: &TabModel, r: &Rules) -> bool {
    card_group_of(tab, model::stage_of(tab, r)).is_none()
}

/// The shelf's stages in the board's order: where a tab's PR or landing
/// stands, then the loops and reminders, then the idle tabs and those with
/// no Claude, then other repositories'. A stage not listed here follows
/// them (`tab_groups`), so no tab is left out of the view.
pub(crate) const SHELF: [model::Stage; 11] = [
    model::Stage::Failing,
    model::Stage::Landing,
    model::Stage::Queued,
    model::Stage::Deploy,
    model::Stage::Merged,
    model::Stage::Scheduled,
    model::Stage::Later,
    model::Stage::Idle,
    model::Stage::Other,
    model::Stage::RemindersElsewhere,
    model::Stage::OtherRepos,
];

/// The column the cards start at, under their group's label.
pub(crate) const CARD_X: usize = 1;

/// How many cards go side by side on a screen `cols` wide: as many as fit
/// at their least width after the column they start at, at most
/// `MOST_ACROSS`.
pub fn across(cols: usize) -> usize {
    ((cols.saturating_sub(CARD_X) + CARD_GAP) / (CARD_W + CARD_GAP)).clamp(1, MOST_ACROSS)
}

/// The card columns' x and width, sharing the screen's width equally from
/// `x0`: the column under their label's first letter (`CARD_X`) to the
/// screen's edge, or, from 0, to the column before the last, which a
/// scroll bar takes.
pub(crate) fn card_columns(cols: usize, across: usize, x0: usize) -> Vec<(usize, usize)> {
    let room = cols.saturating_sub(CARD_X);
    let each = Col::Stretch {
        weight: 1,
        min: CARD_W.min(room),
        max: None,
    };
    kit::columns(&vec![each; across], room, CARD_GAP, &[])
        .into_iter()
        .flatten()
        .map(|(x, w)| (x + x0, w))
        .collect()
}

/// The tabs' groups as UX 2.0 draws them: the groups of cards (Needs you,
/// then Working, each stage in it in the sidebar's order), then the
/// shelf's stages, each with its tabs as indices into `tabs`.
pub(crate) fn tab_groups(tabs: &[TabModel], r: &Rules) -> Vec<(model::Stage, Vec<usize>)> {
    let staged: Vec<(model::Stage, Vec<usize>)> = model::grouped(tabs, None, r)
        .into_iter()
        .map(|s| {
            let at = s
                .tabs
                .iter()
                .map(|t| tabs.iter().position(|x| x.id == t.id).unwrap_or(0))
                .collect();
            (s.stage, at)
        })
        .collect();
    let mut groups: Vec<(model::Stage, Vec<usize>)> = Vec::new();
    for group in [model::Stage::Needs, model::Stage::Working] {
        let mut at: Vec<usize> = staged
            .iter()
            .flat_map(|(s, at)| {
                at.iter()
                    .copied()
                    .filter(move |&i| card_group_of(&tabs[i], *s) == Some(group))
            })
            .collect();
        // Working's stages as one group, by the tabs' numbers, as each
        // of them orders its own.
        if group == model::Stage::Working {
            at.sort_by_key(|&i| (tabs[i].index, tabs[i].place));
        }
        if !at.is_empty() {
            groups.push((group, at));
        }
    }
    // The shelf: each stage's tabs that are no card, the stages the list
    // names first.
    let shelved = |stage: model::Stage, at: &[usize]| -> Option<(model::Stage, Vec<usize>)> {
        let left: Vec<usize> = at
            .iter()
            .copied()
            .filter(|&i| card_group_of(&tabs[i], stage).is_none())
            .collect();
        (!left.is_empty()).then_some((stage, left))
    };
    for stage in SHELF {
        groups.extend(
            staged
                .iter()
                .filter(|(s, _)| *s == stage)
                .filter_map(|(s, at)| shelved(*s, at)),
        );
    }
    groups.extend(
        staged
            .iter()
            .filter(|(s, _)| !SHELF.contains(s))
            .filter_map(|(s, at)| shelved(*s, at)),
    );
    groups
}

/// The Tabs view's grid: its groups and shelf.
pub fn tabs_grid(m: &Mission, cols: usize) -> Grid {
    grid(
        &m.snap.tabs,
        &m.snap.rules,
        cols,
        m.shelf_open,
        repos_folded(m),
    )
}

/// Whether the shelf shows only its labels: with room for one column of
/// cards, until Enter on a label opens it.
pub(crate) fn shelf_folded(cols: usize, open: bool) -> bool {
    across(cols) == 1 && !open
}

/// Whether Other repos, the tabs the sidebar's repository filter leaves
/// out, shows only its label: until Enter or a click opens it, or a /
/// search, whose matches are all reachable.
pub fn repos_folded(m: &Mission) -> bool {
    !m.other_repos_open
        && m.filter
            .as_ref()
            .is_none_or(|f| f.typed().trim().is_empty())
}

/// Whether a stage shows only its label, its first tab standing for it:
/// the shelf's on a narrow screen (`shelf_folded`), and Other repos while
/// `repos_folded`.
pub(crate) fn stage_folded(stage: model::Stage, shelf: bool, repos: bool) -> bool {
    on_shelf(stage) && shelf || stage == model::Stage::OtherRepos && repos
}

/// UX 2.0's Tabs laid out: each group of cards in rows of `across`, then
/// each shelf line a row of its own; a folded group is one row, its first
/// tab standing for its label.
pub fn grid(tabs: &[TabModel], r: &Rules, cols: usize, open: bool, repos_folded: bool) -> Grid {
    let n = across(cols);
    let folded = shelf_folded(cols, open);
    let mut order = Vec::new();
    let mut rows = Vec::new();
    for (stage, at) in tab_groups(tabs, r) {
        let shown: &[usize] = if stage_folded(stage, folded, repos_folded) {
            &at[..1]
        } else {
            &at
        };
        let first = order.len();
        order.extend_from_slice(shown);
        let places: Vec<usize> = (first..order.len()).collect();
        let per_row = if on_shelf(stage) { 1 } else { n };
        rows.extend(places.chunks(per_row).map(<[usize]>::to_vec));
    }
    Grid {
        order,
        shelves: Vec::new(),
        rows,
    }
}

/// A tab's state in a word or two and how long it has been in it, for
/// its card's top edge: "waiting 4m", "working 2m".
pub(crate) fn state_for(tab: &TabModel, r: &Rules) -> String {
    let words = match tab.state {
        TabState::Waiting => "waiting",
        TabState::Working => "working",
        TabState::Background => "in the background",
        TabState::Done => "done",
        TabState::Idle => "idle",
    };
    let ago = when::ago(tab.since, r.now_secs(), Said::Short);
    if ago.is_empty() {
        words.to_string()
    } else {
        format!("{words} {ago}")
    }
}

/// A tab's PR's checks as the board writes them, in their mark's tone: all
/// passed, how many of them have run, or how many failed; "no PR" dim
/// without one. Merged, it says so with Merged's mark, since a merged tab
/// at work again wears its work's mark in its title.
pub(crate) fn checks_words(tab: &TabModel, theme: &Theme) -> Vec<Span<'static>> {
    if tab.merge == Some(model::MergeState::Merged) {
        let words = match (&tab.landed_on, tab.pr) {
            (Some((hash, _)), _) => format!("landed {hash}"),
            (None, Some(n)) => format!("#{n} merged"),
            (None, None) => "merged".into(),
        };
        let (glyph, tone) = Mark::of_badge(Badge::Merged).look();
        return vec![Span::styled(format!("{glyph} {words}"), tone.style(theme))];
    }
    let Some(c) = tab.checks else {
        let words = match tab.pr {
            Some(n) => format!("#{n}"),
            None => "no PR".into(),
        };
        return vec![Span::styled(words, Tone::Dim.style(theme))];
    };
    let total = c.pass + c.fail + c.pending;
    let (mark, words) = if c.fail > 0 {
        (Mark::Failed, format!("{} of {total}", c.fail))
    } else if c.pending > 0 {
        (Mark::Pending, format!("{} of {total}", c.pass))
    } else {
        (Mark::Passed, format!("{} passed", c.pass))
    };
    let (glyph, tone) = mark.look();
    vec![Span::styled(format!("{glyph} {words}"), tone.style(theme))]
}

/// A card's foot, as board 3 draws it: its branch dim, whole where it
/// fits, then its checks two columns after it, and how long the tab has
/// been open dim at the right edge; the age goes first where the card is
/// too narrow, then the branch is cut, never the checks.
pub(crate) fn card_foot(
    tab: &TabModel,
    branch: Option<&str>,
    inner: usize,
    now_secs: i64,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let checks = checks_words(tab, theme);
    let checks_w = text::spans_width(&checks);
    let branch = branch.unwrap_or_default();
    let lead = if branch.is_empty() { 0 } else { 2 };
    let room = inner.saturating_sub(checks_w + lead).max(1);
    let mut line = Vec::new();
    if !branch.is_empty() {
        line.push(Span::styled(
            text::cut(branch, room),
            Tone::Dim.style(theme),
        ));
        line.push(Span::raw("  "));
    }
    line.extend(checks);
    let opened = tab
        .opened
        .map(|at| format!("opened {}", crate::ui::when::span(now_secs - at)))
        .unwrap_or_default();
    let used = text::spans_width(&line);
    if !opened.is_empty() && used + 2 + width(&opened) <= inner {
        line.push(Span::raw(" ".repeat(inner - used - width(&opened))));
        line.push(Span::styled(opened, Tone::Dim.style(theme)));
    }
    line
}

/// A tab's name on its card: with several PRs, the current one's number
/// before it (board 128).
pub(crate) fn card_name(tab: &TabModel) -> String {
    match tab.prs.first().filter(|p| p.current) {
        Some(current) => format!("#{} {}", current.number, tab.name),
        None => tab.name.clone(),
    }
}

/// The PRs a card lists (board 128): a blank line, their label with their
/// count, then a row each, the current one first and marked `›`, its
/// repository when not the tab's, where it stands at the right in its
/// mark's tone. None with one PR or none.
pub(crate) fn pr_lines(tab: &TabModel, inner: usize, theme: &Theme) -> Vec<Vec<Span<'static>>> {
    if tab.prs.is_empty() {
        return Vec::new();
    }
    let mut lines = vec![Vec::new()];
    let count = tab.prs.len().to_string();
    let mut label = card_label("PRs", Tone::Dim, theme);
    let used = text::spans_width(&label);
    label.push(Span::raw(
        " ".repeat(inner.saturating_sub(used + width(&count))),
    ));
    label.push(Span::styled(count, Tone::Dim.style(theme)));
    lines.push(label);
    for pr in &tab.prs {
        let (glyph, tone) = pr.mark.look();
        let right = if pr.standing.is_empty() {
            String::new()
        } else {
            format!("{glyph} {}", pr.standing)
        };
        let mut row = vec![
            Span::styled(if pr.current { "›" } else { " " }, Tone::Needs.bold(theme)),
            Span::styled(
                format!(" #{}", pr.number),
                if pr.current {
                    Tone::Accent.bold(theme)
                } else {
                    Tone::Accent.style(theme)
                },
            ),
        ];
        if pr.elsewhere {
            let name = pr.repo.rsplit('/').next().unwrap_or(&pr.repo).to_string();
            row.push(Span::styled(format!(" {name}"), Tone::Dim.style(theme)));
        }
        let room = inner.saturating_sub(width(&right) + 1);
        let mut row = text::fit_spans(row, room, Style::new());
        row.push(Span::raw(" "));
        row.push(Span::styled(right, tone.style(theme)));
        lines.push(row);
    }
    lines
}

/// A card's foot for a tab following several PRs: its branch, and how many
/// PRs in place of its one PR's checks (board 128).
pub(crate) fn card_foot_prs(
    tab: &TabModel,
    branch: Option<&str>,
    inner: usize,
    theme: &Theme,
) -> Vec<Span<'static>> {
    let count = format!("{} PRs", tab.prs.len());
    let branch = branch.unwrap_or_default();
    let mut line = Vec::new();
    if !branch.is_empty() {
        let room = inner.saturating_sub(width(&count) + 2).max(1);
        line.push(Span::styled(
            text::cut(branch, room),
            Tone::Dim.style(theme),
        ));
        line.push(Span::raw("  "));
    }
    line.push(Span::styled(count, Tone::Dim.style(theme)));
    line
}

/// A section's name inside a card, in capitals and bold in its tone.
pub(crate) fn card_label(text: &str, tone: Tone, theme: &Theme) -> Vec<Span<'static>> {
    // The kit's section label, less the space it starts with at a
    // screen's edge, since the card's border is there.
    kit::label(text, tone, None, width(&text.to_uppercase()) + 1, theme)
        .into_iter()
        .skip(1)
        .collect()
}

/// Text wrapped across a card, at most `most` lines, the last cut with …
/// when there was more.
pub(crate) fn wrapped(
    text: &str,
    inner: usize,
    most: usize,
    style: Style,
) -> Vec<Vec<Span<'static>>> {
    let all = text::wrap(text, inner);
    let more = all.len() > most;
    all.into_iter()
        .take(most)
        .enumerate()
        .map(|(i, line)| {
            let line = if more && i + 1 == most {
                format!("{}…", text::cut(&line, inner.saturating_sub(1)))
            } else {
                line
            };
            vec![Span::styled(line, style)]
        })
        .collect()
}

/// A turn's words for a card: Haiku's sentence once it has one, else the
/// first line of its reply.
pub(crate) fn turn_words(tab: &TabModel) -> Option<String> {
    tab.summary.clone().or_else(|| {
        let reply = tab.turn.as_ref()?.reply.as_deref()?;
        let plain = unlinked(&text::plain(reply));
        plain
            .lines()
            .map(str::trim)
            .find(|l| !l.is_empty())
            .map(str::to_string)
    })
}

/// What a card holds under its top edge, by what its tab is doing, and
/// which of its lines are a numbered option (its line, its number).
pub(crate) struct Inside {
    lines: Vec<Vec<Span<'static>>>,
    /// Whether its last line is a row of chips, which the foot follows
    /// with no row clear between them.
    tight: bool,
}

/// Where a card is and how it is drawn.
pub(crate) struct CardLook<'a> {
    w: usize,
    /// The most rows it may take.
    h: usize,
    chosen: bool,
    hovered: bool,
    /// Whether the chips under Now have room.
    chips: bool,
    screen: Option<&'a super::Screen>,
    /// Whether it shows its screen (`s`).
    shows_screen: bool,
}

/// A card waiting on you: what it asks, word for word, under its kind; its
/// options numbered; and what Claude said before asking.
/// The most lines of what a tab asks a card shows: a request longer than
/// that at a card's least width isn't answered from the card, a number
/// going to the tab, whose prompt shows all of it (`ask_fits`).
pub(crate) const ASK_LINES: usize = 6;

/// The rows inside a card at its tallest, which a request shown whole
/// fits in.
pub(crate) const ASK_ROWS: usize = CARD_H - 5;

/// What a waiting tab asks: its kind, its words and its options. A number
/// answers what the screen shows, so the screen's options win over the
/// hook's; past a call's first question, its words do too.
/// An option: its label, its description, and whether it is known whole
/// (paired with the hook's, or one of Claude Code's own).
pub(crate) type AskOption = (String, String, bool);

pub(crate) fn ask_words(
    tab: &TabModel,
    screen: Option<&super::Screen>,
) -> (String, String, Vec<AskOption>) {
    let screen_options = screen.map(|s| s.options.clone()).unwrap_or_default();
    let bare = |options: Vec<String>, whole: bool| -> Vec<AskOption> {
        options
            .into_iter()
            .map(|o| (o, String::new(), whole))
            .collect()
    };
    let screen_question = screen.map(|s| s.question.clone()).unwrap_or_default();
    let (kind, words, options) = match &tab.ask {
        Some(a) if a.kind == crate::agent::WaitKind::Question && a.questions > 1 => (
            "Question".to_string(),
            if screen_question.is_empty() {
                a.words.clone()
            } else {
                screen_question
            },
            bare(screen_options, false),
        ),
        Some(a) if a.kind == crate::agent::WaitKind::Question => (
            if a.header.is_empty() {
                "Question".to_string()
            } else {
                format!("Question · {}", a.header)
            },
            a.words.clone(),
            {
                // The screen's options in its order, each as the hook gave
                // it whole, with its description; one only the screen has
                // (an answer of your own) as it is.
                // Paired by place, as Claude Code lists them in the hook's
                // order, never by words two options may share.
                let given = |i: usize, label: &str| {
                    a.options
                        .get(i)
                        .is_some_and(|o| o == label || (!label.is_empty() && o.starts_with(label)))
                        .then_some(i)
                };
                let listed: Vec<String> = if screen_options.is_empty() {
                    a.options.clone()
                } else {
                    screen_options
                };
                listed
                    .into_iter()
                    .enumerate()
                    .map(|(at, label)| match given(at, &label) {
                        Some(i) => (
                            a.options[i].clone(),
                            a.details.get(i).cloned().unwrap_or_default(),
                            true,
                        ),
                        None => (label, String::new(), false),
                    })
                    .collect()
            },
        ),
        Some(a) => (
            if a.tool == "Bash" {
                "Bash command".to_string()
            } else {
                a.tool.clone()
            },
            a.words.clone(),
            {
                // Claude Code's own options, whole unless the screen shows
                // more of one than its label.
                let more = screen.map(|s| s.more.clone()).unwrap_or_default();
                screen_options
                    .into_iter()
                    .enumerate()
                    .map(|(at, o)| {
                        let whole = !more.contains(&(at as u32 + 1));
                        (o, String::new(), whole)
                    })
                    .collect()
            },
        ),
        None => {
            let words = tab
                .turn
                .as_ref()
                .and_then(|t| t.pending.clone())
                .or_else(|| tab.wait.clone())
                .unwrap_or_default();
            (
                "Waiting on you".to_string(),
                words,
                bare(screen_options, false),
            )
        }
    };
    (kind, words, options)
}

/// The most lines of an option's description a card shows.
pub(crate) const DETAIL_LINES: usize = 2;

/// Whether a waiting card shows all of what its tab asks, at a card's
/// least width, else it says the tab has all of it: a request known whole
/// (`ask_whole`) that takes no more than the rows a card has (`ASK_ROWS`).
pub fn ask_fits(tab: &TabModel, screen: Option<&super::Screen>) -> bool {
    ask_sized(tab, screen, true)
}

/// Whether what a waiting tab asks is known whole, whatever a card has
/// room for: what a menu opened away from a card answers from (the
/// sidebar's, a reminder's), which shows the
/// request itself.
pub fn ask_whole(tab: &TabModel, screen: Option<&super::Screen>) -> bool {
    ask_sized(tab, screen, false)
}

/// `ask_fits` with `on_card`, else `ask_whole`: a question asking one
/// thing, its options' descriptions short enough to show, or a Bash
/// command, which its words are whole; on a card, all of it within the
/// card's rows too. Any other permission (an edit's change, a connector's
/// input), or a call of several questions (whose later options'
/// descriptions the hook doesn't give), is more than is kept.
pub(crate) fn ask_sized(tab: &TabModel, screen: Option<&super::Screen>, on_card: bool) -> bool {
    let whole = tab.ask.as_ref().is_some_and(|a| match a.kind {
        crate::agent::WaitKind::Question => a.questions <= 1,
        crate::agent::WaitKind::Permission => a.tool == "Bash" && !a.words.is_empty(),
    });
    let (_, words, options) = ask_words(tab, screen);
    // A description's rows as the card lays them out, a blank one between
    // its paragraphs counted, since the card takes its first
    // `DETAIL_LINES` whatever they hold; none for an option without one.
    let detail_rows = |d: &str| {
        if d.trim().is_empty() {
            0
        } else {
            text::wrap(d, CARD_W - 4 - 3).len()
        }
    };
    let details_fit = options
        .iter()
        .all(|(_, d, _)| detail_rows(d) <= DETAIL_LINES);
    // Its options under a row clear, each with its description's rows.
    let option_rows = if options.is_empty() {
        0
    } else {
        1 + options
            .iter()
            .map(|(_, d, _)| 1 + detail_rows(d))
            .sum::<usize>()
    };
    whole
        && details_fit
        && ask_lines(tab, &words, CARD_W - 4).is_some_and(|l| {
            l.len() <= ASK_LINES && (!on_card || 1 + l.len() + option_rows <= ASK_ROWS)
        })
}

/// What a tab asks laid out in `cols`: a command character for character,
/// every space kept (two spaces in a quoted name are another name), `None`
/// when it holds a character a card can't draw (a tab, an escape); a
/// question wrapped on its words.
pub(crate) fn ask_lines(tab: &TabModel, words: &str, cols: usize) -> Option<Vec<String>> {
    let command = tab
        .ask
        .as_ref()
        .is_some_and(|a| a.kind == crate::agent::WaitKind::Permission);
    if !command {
        return Some(text::wrap(words, cols));
    }
    if words.chars().any(|c| c.is_control() && c != '\n') {
        return None;
    }
    let cols = cols.max(1);
    let mut out = Vec::new();
    for line in words.split('\n') {
        let mut now = String::new();
        let mut used = 0;
        for c in line.chars() {
            let w = width(c.encode_utf8(&mut [0; 4]));
            if used + w > cols {
                out.push(std::mem::take(&mut now));
                used = 0;
            }
            now.push(c);
            used += w;
        }
        out.push(now);
    }
    Some(out)
}

pub(crate) fn asks_inside(tab: &TabModel, look: &CardLook, rows: usize, theme: &Theme) -> Inside {
    let inner = look.w.saturating_sub(4);
    let (kind, words, options) = ask_words(tab, look.screen);
    let options: Vec<AskOption> = options.into_iter().take(9).collect();
    let before = tab
        .turn
        .as_ref()
        .and_then(|t| t.before.as_deref())
        .map(|b| unlinked(&text::plain(b)))
        .unwrap_or_default();
    let mut lines = vec![card_label(&kind, Tone::Needs, theme)];
    // The words first, whole up to `ASK_LINES`; one longer says where
    // the rest is. Before it asked takes what is left.
    let laid = ask_lines(tab, &words, inner).unwrap_or_else(|| text::wrap(&words, inner));
    let style = Tone::Text.style(theme);
    if ask_fits(tab, look.screen) {
        lines.extend(laid.into_iter().map(|l| vec![Span::styled(l, style)]));
    } else {
        lines.extend(
            laid.into_iter()
                .take(ASK_LINES - 1)
                .map(|l| vec![Span::styled(l, style)]),
        );
        lines.push(vec![Span::styled(
            "the tab shows all of it",
            Tone::Dim.style(theme),
        )]);
    }
    // The options as the question lists them, with no numbers: Enter's
    // menu answers with one.
    if !options.is_empty() {
        lines.push(Vec::new());
        for (option, detail, _) in &options {
            let text = text::cut(option, inner.saturating_sub(5));
            lines.push(kit::option(
                &text,
                None,
                inner.saturating_sub(1),
                false,
                theme,
            ));
            // Its description under it, dim, as the prompt shows it.
            for line in wrapped(
                detail,
                inner.saturating_sub(3),
                DETAIL_LINES,
                Tone::Dim.style(theme),
            )
            .into_iter()
            .filter(|l| !l.iter().all(|s| s.content.trim().is_empty()))
            {
                let mut indented = vec![Span::raw("   ")];
                indented.extend(line);
                lines.push(indented);
            }
        }
    }
    // Only with room for its label and a line of it under what it asks.
    if !before.is_empty() && lines.len() + 3 <= rows {
        lines.push(Vec::new());
        lines.push(card_label("Before it asked", Tone::Dim, theme));
        let room = rows.saturating_sub(lines.len()).clamp(1, 5);
        lines.extend(wrapped(&before, inner, room, Tone::Dim.style(theme)));
    }
    Inside {
        lines,
        tight: false,
    }
}

/// A working card: this turn so far, then the call it is on now and for
/// how long, then the chips for its phase, review round and diff.
pub(crate) fn doing_inside(tab: &TabModel, look: &CardLook, r: &Rules, theme: &Theme) -> Inside {
    let inner = look.w.saturating_sub(4);
    let mut lines = Vec::new();
    if tab.summary.is_some() || tab.turn.is_some() {
        lines.push(card_label("This turn", Tone::Dim, theme));
    }
    match (&tab.summary, tab.turn.as_ref()) {
        (Some(summary), _) => lines.extend(wrapped(summary, inner, 3, Tone::Text.style(theme))),
        (None, Some(turn)) => {
            let prompt = unlinked(&text::plain(&turn.prompt));
            lines.extend(wrapped(
                &format!("› {prompt}"),
                inner,
                2,
                Tone::Dim.style(theme),
            ));
            if let Some(words) = turn_words(tab) {
                lines.extend(wrapped(&words, inner, 2, Tone::Text.style(theme)));
            }
        }
        (None, None) => {}
    }
    if !lines.is_empty() {
        lines.push(Vec::new());
    }
    lines.push(card_label("Now", Tone::Working, theme));
    let (tool, arg, since) = match &tab.doing {
        Some(d) => (
            d.tool.clone(),
            d.arg.split('\n').next().unwrap_or("").to_string(),
            Some(d.since),
        ),
        None => (
            // Between calls it is thinking; compacting says so itself.
            tab.activity
                .clone()
                .filter(|a| a == "compacting context")
                .unwrap_or_else(|| "thinking".into()),
            String::new(),
            None,
        ),
    };
    // Waiting for a slot of the queue for heavy work, its mark is the
    // slot's and its time how long it has waited (board 79).
    let waiting = tab.slot.as_ref().filter(|s| s.waiting());
    let since = waiting.map(|s| s.since).or(since);
    let how_long = since.map_or_else(String::new, |s| {
        when::ago(Some(s), r.now_secs(), Said::Short)
    });
    let at = kit::columns(
        &[
            Col::Fixed {
                min: 1,
                natural: 1,
                cap: 1,
            },
            Col::Fixed {
                min: 4,
                natural: width(&tool),
                cap: 16,
            },
            Col::Stretch {
                weight: 1,
                min: 0,
                max: None,
            },
            Col::Right {
                natural: width(&how_long),
                cap: 6,
            },
        ],
        inner,
        1,
        &[],
    );
    let mut now = Vec::new();
    let parts = [
        vec![kit::mark(
            if waiting.is_some() {
                Mark::Slot
            } else {
                Mark::Working
            },
            0,
            theme,
        )],
        vec![Span::styled(tool, Tone::Text.bold(theme))],
        vec![Span::styled(arg, Tone::Dim.style(theme))],
        vec![Span::styled(how_long, Tone::Dim.style(theme))],
    ];
    for (spans, place) in parts.into_iter().zip(at) {
        if let Some(place) = place {
            kit::place(&mut now, spans, place);
        }
    }
    lines.push(now);
    let mut tight = false;
    if look.chips {
        let mut chips: Vec<Span<'static>> = Vec::new();
        // The slot it waits for, with its place, or the one it holds, dim.
        if let Some(slot) = &tab.slot {
            let tone = if slot.waiting() {
                Tone::Working
            } else {
                Tone::Dim
            };
            chips.extend(kit::chip(&slot.chip(), tone, false, theme));
        }
        if let Some(way) = tab.way {
            chips.extend(kit::way_chip(way.chip(), false, theme));
        }
        if let Some(phase) = tab.phase.as_deref().filter(|p| !p.is_empty()) {
            chips.extend(kit::chip(phase, Tone::Working, false, theme));
        }
        if tab.round > 0 {
            chips.extend(kit::chip(
                &crate::sidebar::model::round_words(tab, tab.round),
                Tone::Landing,
                false,
                theme,
            ));
        }
        if let Some((add, del)) = tab.size {
            chips.extend(kit::chip(
                &format!("+{add} −{del}"),
                Tone::Dim,
                false,
                theme,
            ));
        }
        if !chips.is_empty() {
            lines.push(Vec::new());
            lines.push(chips);
            tight = true;
        }
    }
    Inside { lines, tight }
}

/// A card neither waiting nor working: what its last turn did, and its
/// state in words.
pub(crate) fn last_inside(tab: &TabModel, look: &CardLook, r: &Rules, theme: &Theme) -> Inside {
    let inner = look.w.saturating_sub(4);
    // A finished tab's in the tone of its mark, until you look at it.
    let tone = if tab.state == TabState::Done {
        Tone::Done
    } else {
        Tone::Dim
    };
    let mut lines = vec![card_label("Last turn", tone, theme)];
    match turn_words(tab) {
        Some(words) => lines.extend(wrapped(&words, inner, 5, Tone::Text.style(theme))),
        None => lines.push(vec![Span::styled(
            tab.path
                .as_ref()
                .map(crate::paths::tilde)
                .unwrap_or_default(),
            Tone::Dim.style(theme),
        )]),
    }
    lines.push(Vec::new());
    lines.extend(wrapped(
        &model::state_words(tab, r),
        inner,
        2,
        Tone::Dim.style(theme),
    ));
    Inside {
        lines,
        tight: false,
    }
}

/// What a tab's card holds, before it is drawn at its row's
/// height: its top edge's words, the lines inside it, and its foot.
pub(crate) struct Card {
    title: Vec<Span<'static>>,
    right: Vec<Span<'static>>,
    lines: Vec<Vec<Span<'static>>>,
    /// Whether the foot follows the lines with no row clear between.
    tight: bool,
    foot: Vec<Span<'static>>,
    /// Its edge's color, or none for the chosen card's accent bar.
    edge: Option<Color>,
    w: usize,
    theme: Theme,
}

impl Card {
    /// The rows it takes: its edges, a row clear under the top one, its
    /// lines, a row clear over the foot unless they end in chips, and the
    /// foot.
    fn height(&self) -> usize {
        4 + self.lines.len() + usize::from(!self.tight)
    }

    /// The card `rows` tall, as the kit's card: the foot on its last row
    /// inside, whatever its lines leave clear over it.
    fn drawn(self, rows: usize) -> Vec<Vec<Span<'static>>> {
        let inside_rows = rows.saturating_sub(2);
        let mut inside = vec![Vec::new()];
        inside.extend(self.lines);
        inside.truncate(inside_rows.saturating_sub(1));
        inside.resize(inside_rows.saturating_sub(1), Vec::new());
        inside.push(self.foot);
        match self.edge {
            Some(edge) => kit::card(self.w, rows, self.title, self.right, &inside, edge),
            None => kit::chosen_card(self.w, rows, self.title, self.right, &inside, &self.theme),
        }
    }
}

/// A tab's card (board 3), the kit's card: its mark, its number in its
/// color and its name on the top edge, cut only where the edge has no room,
/// its state and how long at the edge's right end, the edge the plain rule
/// (the tab's color under the mouse, and when chosen the kit's accent bar,
/// board 143), what it is about inside by what it is doing (or, with `s`,
/// its screen's last lines), and its branch and checks at its foot.
pub(crate) fn card_2(tab: &TabModel, look: &CardLook, frame: usize, m: &Mission) -> Card {
    let snap = &m.snap;
    let (r, theme) = (&snap.rules, &snap.theme);
    let inner = look.w.saturating_sub(4);
    // The most rows inside it: less its edges, the row under the top one,
    // the foot and the row over it.
    let rows = look.h.saturating_sub(5);
    let mark = Mark::of_badge(model::badge_state(tab, r));
    let color = tab.color.map(Color::from).unwrap_or(theme.bright);
    let edge = if look.chosen {
        None
    } else if look.hovered {
        Some(color)
    } else {
        Some(kit::border(theme))
    };
    let words = state_for(tab, r);
    let number = tab.index.to_string();
    // The edge's corner and spaces, the mark and the number before the
    // name, and the state after it.
    // A status you set: the kit's chip after its name (board 158).
    let by_you = model::by_hand(tab, r)
        .is_some()
        .then(|| kit::chip(model::BY_YOU, Tone::Dim, false, theme));
    let chip_w = by_you.as_ref().map_or(0, |c| 1 + kit::spans_width(c));
    let name_room = look
        .w
        .saturating_sub(5 + width(&words) + 2 + 2 + width(&number) + 1 + chip_w);
    let right = vec![Span::styled(words, mark.look().1.style(theme))];
    let mut title = vec![
        kit::mark(mark, frame, theme),
        Span::raw(" "),
        Span::styled(number, bold(color)),
        Span::raw(" "),
        Span::styled(
            text::cut(&card_name(tab), name_room.max(1)),
            bold(theme.bright),
        ),
    ];
    if let Some(chip) = by_you {
        title.push(Span::raw(" "));
        title.extend(chip);
    }
    let inside = if look.shows_screen {
        let lines: &[Vec<Span<'static>>] = look.screen.map_or(&[], |s| &s.lines[..]);
        let shown = &lines[lines.len().saturating_sub(rows)..];
        let mut out = vec![Vec::new(); rows - shown.len()];
        out.extend(shown.iter().cloned());
        Inside {
            lines: out,
            tight: false,
        }
    } else {
        match tab.state {
            TabState::Waiting => asks_inside(tab, look, rows, theme),
            TabState::Working => doing_inside(tab, look, r, theme),
            // Between turns with only its background running: its last
            // turn, and what runs behind it in the state's words.
            _ => last_inside(tab, look, r, theme),
        }
    };
    let most = rows + usize::from(inside.tight);
    let branch = look.screen.and_then(|s| s.branch.as_deref());
    // A tab following several PRs lists them under what it is doing, as
    // much of that kept as leaves them room (board 128).
    let prs = if look.shows_screen {
        Vec::new()
    } else {
        pr_lines(tab, inner, theme)
    };
    let mut lines: Vec<Vec<Span<'static>>> = inside
        .lines
        .into_iter()
        .take(most.saturating_sub(prs.len()))
        .collect();
    lines.extend(prs);
    let mut foot = card_foot(tab, branch, inner, r.now_secs(), theme);
    if !tab.prs.is_empty() {
        foot = card_foot_prs(tab, branch, inner, theme);
    }
    Card {
        title,
        right,
        lines: lines.into_iter().take(most).collect(),
        tight: inside.tight,
        foot,
        edge,
        w: look.w,
        theme: *theme,
    }
}

/// A shelf line: its mark, its number in its color, its name, how long (or
/// its place in line to land) at a fixed column, and what its last turn
/// did, which is the first to go on a narrow screen.
pub(crate) fn shelf_line(
    tab: &TabModel,
    widths: (usize, usize),
    cols: usize,
    chosen: bool,
    m: &Mission,
) -> Line {
    let (r, theme) = (&m.snap.rules, &m.snap.theme);
    let (name_w, when_w) = widths;
    let when = if tab.landing.is_some() {
        model::landing_words(tab)
    } else {
        when::ago(tab.since, r.now_secs(), Said::Short)
    };
    // A landing tab's state is its place in line, said already.
    // A tab with no Claude is where it is.
    let what = turn_words(tab)
        .or_else(|| {
            tab.claude
                .is_none()
                .then(|| tab.path.as_ref().map(crate::paths::tilde))
                .flatten()
        })
        .or_else(|| tab.landing.is_none().then(|| model::state_words(tab, r)))
        .unwrap_or_default();
    // A merged tab at work again is on another group's shelf: its words
    // say it merged before its turn's (state_words says it itself).
    let what = if tab.merge == Some(model::MergeState::Merged)
        && model::badge_state(tab, r) != Badge::Merged
        && (turn_words(tab).is_some() || tab.claude.is_none())
    {
        format!("{} · {what}", model::merge_words(tab))
    } else {
        what
    };
    // A reminder come due in another repository than the filter's names it.
    let what = match tab.from_repo.as_ref().filter(|_| tab.outside_filter) {
        Some(repo) => format!("{repo} · {what}"),
        None => what,
    };
    let number = tab.index.to_string();
    let at = kit::columns(
        &[
            Col::Fixed {
                min: 1,
                natural: 1,
                cap: 1,
            },
            Col::Fixed {
                min: 1,
                natural: width(&number).max(2),
                cap: 4,
            },
            Col::Fixed {
                min: 6,
                natural: name_w,
                cap: SHELF_NAME,
            },
            Col::Fixed {
                min: 0,
                natural: when_w,
                cap: 22,
            },
            Col::Stretch {
                weight: 1,
                min: 16,
                max: None,
            },
        ],
        cols.saturating_sub(2),
        2,
        &[4],
    );
    let color = tab.color.map(Color::from).unwrap_or(theme.bright);
    let name_style = if chosen {
        bold(theme.bright)
    } else {
        Tone::Text.style(theme)
    };
    let right_aligned =
        |text: String, w: usize| format!("{}{text}", " ".repeat(w.saturating_sub(width(&text))));
    let parts = [
        vec![kit::mark(
            Mark::of_badge(model::badge_state(tab, r)),
            m.snap.frame,
            theme,
        )],
        vec![Span::styled(
            right_aligned(number, at[1].map_or(0, |(_, w)| w)),
            bold(color),
        )],
        vec![Span::styled(tab.name.clone(), name_style)],
        vec![Span::styled(
            right_aligned(when, at[3].map_or(0, |(_, w)| w)),
            Tone::Dim.style(theme),
        )],
        // A landing tab's line leads with the way it lands by (board 193).
        tab.way
            .map(|w| kit::way_chip(w.chip(), m.snap.caps, theme))
            .unwrap_or_default()
            .into_iter()
            .chain([Span::styled(what, Tone::Dim.style(theme))])
            .collect(),
    ];
    let mut spans = vec![Span::raw(" ")];
    for (part, place) in parts.into_iter().zip(at) {
        if let Some((x, w)) = place {
            kit::place(&mut spans, part, (x + 1, w));
        }
    }
    Line {
        spans: text::fit_spans(spans, cols, Style::new()),
        fill: chosen.then(|| kit::Surface::Chosen.color(theme)),
    }
}

/// UX 2.0's Tabs (board 3, laid out as board 45 says): each group of cards
/// (Needs you, Working) under its label with its count, as many cards side
/// by side as fit at their least width sharing the width equally, a row of
/// them as tall as its tallest holds; then the shelf, every other stage a
/// line a tab, folded to their labels when only one card fits; scrolled to
/// keep the chosen one in view, the cards a column to the left while a
/// scroll bar has the last one.
pub(crate) fn cards(
    m: &Mission,
    cols: usize,
    body: usize,
    top_row: usize,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
) {
    let snap = &m.snap;
    let (r, theme) = (&snap.rules, &snap.theme);
    let groups = tab_groups(&snap.tabs, r);
    if groups.is_empty() {
        lines.push(
            Row::default()
                .put("  No tabs.", fg(theme.dim))
                .take()
                .line(cols, None),
        );
        return;
    }
    let n = across(cols);
    let folded = shelf_folded(cols, m.shelf_open);
    let repos = repos_folded(m);
    // A card showing its screen is as tall as the view has room for under
    // its label; any other keeps the rows a request shown whole counts on
    // (`ask_fits`), whatever the view's height, and scrolls with the rest.
    let screen_h = if body > CARD_H + 1 {
        CARD_H
    } else {
        body.saturating_sub(1).max(8)
    };
    let shelf: Vec<&TabModel> = groups
        .iter()
        .filter(|(s, _)| on_shelf(*s))
        .flat_map(|(_, at)| at.iter().map(|&i| &snap.tabs[i]))
        .collect();
    let name_w = kit::natural(shelf.iter().map(|t| t.name.as_str()));
    let when_w = shelf
        .iter()
        .map(|t| {
            width(&if t.landing.is_some() {
                model::landing_words(t)
            } else {
                when::ago(t.since, r.now_secs(), Said::Short)
            })
        })
        .max()
        .unwrap_or(0);
    // Each card's or line's place: its first and last line, its columns,
    // its place in the order.
    type Places = Vec<(usize, usize, usize, usize, usize)>;
    // The view's lines with the cards from column `x0`, each card's and
    // line's place, and the chosen one's first line and the one after its
    // last.
    let lay = |x0: usize| -> (Vec<Line>, Places, usize, usize) {
        let xs = card_columns(cols, n, x0);
        let mut drawn: Vec<Line> = Vec::new();
        let mut at: Places = Vec::new();
        let mut place = 0usize;
        let (mut cursor_top, mut cursor_bottom) = (0, 0);
        for (stage, tabs_in) in &groups {
            if !drawn.is_empty() {
                drawn.push(Line {
                    spans: vec![Span::raw(" ".repeat(cols))],
                    fill: None,
                });
            }
            let label_at = drawn.len();
            let count = Some(tabs_in.len());
            let mut label = match stage.mark() {
                Some(mark) => {
                    // Turning while one of its tabs works, still otherwise.
                    let turning = tabs_in
                        .iter()
                        .any(|&i| kit::spins(model::badge_state(&snap.tabs[i], r)));
                    let frame = if turning { snap.frame } else { 0 };
                    kit::marked_label(mark, frame, stage.title(), count, cols, theme)
                }
                None => {
                    let tone = Mark::of_badge(stage.color()).look().1;
                    kit::label(stage.title(), tone, count, cols, theme)
                }
            };
            if stage_folded(*stage, folded, repos) {
                let chosen = m.cursor == place as isize;
                if chosen {
                    label = label
                        .into_iter()
                        .map(|s| {
                            let style = s.style.add_modifier(Modifier::REVERSED);
                            Span::styled(s.content, style)
                        })
                        .collect();
                    cursor_top = label_at;
                    cursor_bottom = label_at + 1;
                }
                drawn.push(Line {
                    spans: label,
                    fill: None,
                });
                at.push((label_at, label_at, 0, cols, place));
                place += 1;
                continue;
            }
            drawn.push(Line {
                spans: label,
                fill: None,
            });
            if on_shelf(*stage) {
                for &i in tabs_in {
                    let tab = &snap.tabs[i];
                    let chosen = m.cursor == place as isize;
                    let y = drawn.len();
                    if chosen {
                        // Its label kept in sight with it while both fit.
                        cursor_top = if y + 1 - label_at <= body {
                            label_at
                        } else {
                            y
                        };
                        cursor_bottom = y + 1;
                    }
                    drawn.push(shelf_line(tab, (name_w, when_w), cols, chosen, m));
                    at.push((y, y, 0, cols, place));
                    place += 1;
                }
                continue;
            }
            for row in tabs_in.chunks(n) {
                let top = drawn.len();
                let held: Vec<Card> = row
                    .iter()
                    .enumerate()
                    .map(|(c, &i)| {
                        let tab = &snap.tabs[i];
                        let at = place + c;
                        let chosen = m.cursor == at as isize;
                        // A tab with no Claude is about what its screen shows.
                        let shows_screen = tab.claude.is_none()
                            || (m.card_screen == Some((tab.id, m.cursor)) && chosen);
                        let look = CardLook {
                            w: xs[c].1,
                            h: if shows_screen { screen_h } else { CARD_H },
                            chosen,
                            hovered: m.hover == Some(Spot::Index(at as isize)),
                            chips: n >= 3,
                            screen: snap.screens.get(&tab.id),
                            shows_screen,
                        };
                        card_2(tab, &look, snap.frame, m)
                    })
                    .collect();
                // The row as tall as its tallest card holds.
                let card_h = held
                    .iter()
                    .map(Card::height)
                    .max()
                    .unwrap_or(CARD_H)
                    .min(CARD_H);
                let mut row_lines: Vec<Vec<Span<'static>>> = vec![Vec::new(); card_h];
                for (c, card) in held.into_iter().enumerate() {
                    let (x, w) = xs[c];
                    let chosen = m.cursor == place as isize;
                    for (line, spans) in row_lines.iter_mut().zip(card.drawn(card_h)) {
                        kit::place(line, spans, (x, w));
                    }
                    at.push((top, top + card_h - 1, x, x + w, place));
                    if chosen {
                        cursor_top = if row.as_ptr() == tabs_in.as_ptr() {
                            label_at
                        } else {
                            top
                        };
                        cursor_bottom = top + card_h;
                    }
                    place += 1;
                }
                for spans in row_lines {
                    drawn.push(Line {
                        spans: text::fit_spans(spans, cols, Style::new()),
                        fill: None,
                    });
                }
            }
        }
        (drawn, at, cursor_top, cursor_bottom)
    };
    let mut laid = lay(CARD_X);
    // With more than the screen holds, a scroll bar has the last column,
    // so the cards end before it.
    if r.scroll_bars && laid.0.len() > body {
        laid = lay(0);
    }
    let (drawn, at, cursor_top, cursor_bottom) = laid;
    let start = cursor_top.min(cursor_bottom.saturating_sub(body));
    let end = start + body;
    let from = lines.len();
    lines.extend(drawn.iter().skip(start).take(body).cloned());
    rows_bar(&mut lines[from..], (drawn.len(), start, body), cols, m);
    let shown = |y: usize| y >= start && y < end;
    for (top, bottom, x0, x1, index) in at {
        for y in (top..=bottom).filter(|y| shown(*y)) {
            hits.push(HitBox {
                y: (y - start + top_row) as u16,
                x0: x0 as u16,
                x1: x1.saturating_sub(1) as u16,
                spot: Spot::Index(index as isize),
            });
        }
    }
}

/// A scroll bar in the last column of a view's rows, `cols` wide, while
/// they run past the screen (Settings' `scroll_bars`): the Tabs view's
/// cards, which end a column before it then, and a list's rows, laid out a
/// column narrower for it. They
/// scroll to keep the chosen card or row in view, so the bar shows where
/// that is and takes no click.
pub(crate) fn rows_bar(
    lines: &mut [Line],
    (total, top, body): (usize, usize, usize),
    cols: usize,
    m: &Mission,
) {
    if !m.snap.rules.scroll_bars || cols < 2 {
        return;
    }
    let bar = kit::scrollbar(total, top, body, body, &m.snap.theme);
    for (line, mark) in lines.iter_mut().zip(bar) {
        let mut spans = text::clip_spans(std::mem::take(&mut line.spans), cols - 1);
        spans.push(mark);
        line.spans = spans;
    }
}

/// The Tabs view under the bar: the line of the note worked continuously
/// leading it, where the cursor's -1 is (src/autopilot), then the cards.
pub(crate) fn draw(
    m: &Mission,
    cols: usize,
    rows: usize,
    lines: &mut Vec<Line>,
    hits: &mut Vec<HitBox>,
) {
    if let Some(pilot) = &m.snap.pilot {
        hits.push(HitBox {
            y: lines.len() as u16,
            x0: 0,
            x1: cols.saturating_sub(1) as u16,
            spot: Spot::Index(-1),
        });
        let lit = m.hover == Some(Spot::Index(-1));
        lines.push(crate::autopilot::line::line(
            pilot,
            cols,
            m.cursor == -1,
            lit,
            &m.snap.theme,
        ));
    }
    let body = rows.saturating_sub(1 + lines.len());
    let top = lines.len();
    cards(m, cols, body, top, lines, hits);
}

/// How many tabs the Tabs view holds and how many of them need you, as
/// board 3 ends its header: "11 tabs · 3 need you".
pub(crate) fn tabs_words(tabs: &[TabModel], r: &Rules) -> String {
    let n = tabs.len();
    let needs = model::needs_you(tabs, r).len();
    let all = format!("{n} tab{}", if n == 1 { "" } else { "s" });
    match needs {
        0 => all,
        1 => format!("{all} · 1 needs you"),
        _ => format!("{all} · {needs} need you"),
    }
}

/// j and k on the Tabs view: a row of cards, keeping the column as far as
/// the row reaches; the line of the note worked continuously above the
/// first row.
pub(crate) fn row_step(m: &Mission, by: isize) -> isize {
    let g = super::tabs_view::tabs_grid(m, m.laid().0 as usize);
    // The line of the note worked continuously, above the first row: j goes
    // down to the first card, and k from the first row up to it.
    if m.cursor < 0 {
        return match g.rows.first().and_then(|r| r.first()) {
            Some(&first) if by > 0 => first as isize,
            _ => m.cursor,
        };
    }
    let cursor = m.cursor.max(0) as usize;
    let holding: Vec<usize> = g
        .rows
        .iter()
        .enumerate()
        .filter(|(_, r)| r.contains(&cursor))
        .map(|(i, _)| i)
        .collect();
    let Some(&at) = (if by > 0 {
        holding.last()
    } else {
        holding.first()
    }) else {
        return m.cursor;
    };
    let Some(next) = at.checked_add_signed(by).and_then(|i| g.rows.get(i)) else {
        return if by < 0 && super::serve::floor(m) < 0 {
            -1
        } else {
            m.cursor
        };
    };
    let column = g.rows[at].iter().position(|c| *c == cursor).unwrap_or(0);
    next[column.min(next.len() - 1)] as isize
}

/// The tab of the chosen card on the Tabs view.
pub(crate) fn chosen_tab(m: &Mission) -> Option<crate::mux::TabId> {
    if m.view != 0 {
        return None;
    }
    let at = usize::try_from(m.cursor).ok()?;
    m.order().get(at).copied()
}

/// Whether the chosen place is a label of the shelf folded on a narrow
/// screen, which Enter opens.
pub(crate) fn shelf_label_chosen(m: &Mission) -> bool {
    if m.view != 0 || m.shelf_open {
        return false;
    }
    if across(m.laid().0 as usize) > 1 {
        return false;
    }
    chosen_tab(m).is_some_and(|tab| {
        m.snap
            .tabs
            .iter()
            .any(|t| t.id == tab && on_shelf_tab(t, &m.snap.rules))
    })
}

/// Whether the chosen place is the label of Other repos folded while the
/// sidebar's repository filter is on, which Enter opens.
pub(crate) fn repos_label_chosen(m: &Mission) -> bool {
    if m.view != 0 || !repos_folded(m) {
        return false;
    }
    chosen_tab(m).is_some_and(|tab| {
        m.snap.tabs.iter().any(|t| {
            t.id == tab
                && crate::sidebar::model::stage_of(t, &m.snap.rules)
                    == crate::sidebar::model::Stage::OtherRepos
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mission::render::screen;
    use crate::mission::render::tests::{mission, tab, texts};
    use crate::mux::TabId;
    use crate::sidebar::model::tests::rules;

    #[test]
    fn a_cards_foot_says_how_long_its_tab_has_been_open_and_drops_it_first() {
        let words = |spans: Vec<Span<'static>>| -> String {
            spans.iter().map(|s| s.content.as_ref()).collect()
        };
        let mut t = tab(1, "work");
        t.opened = Some(1_000);
        let now = 1_000 + 72 * 60;
        let wide = words(card_foot(&t, Some("main"), 50, now, &Theme::DARK));
        assert!(wide.starts_with("main  no PR"), "{wide}");
        assert!(
            wide.ends_with("opened 1h12m") && width(&wide) == 50,
            "{wide}"
        );
        assert!(wide.contains("opened 1h12m"), "{wide}");
        let narrow = words(card_foot(&t, Some("main"), 16, now, &Theme::DARK));
        assert!(!narrow.contains("opened"), "{narrow}");
        t.opened = None;
        let none = words(card_foot(&t, Some("main"), 50, now, &Theme::DARK));
        assert!(!none.contains("opened"), "{none}");
        // A branch too long for the card is cut, never the checks.
        let long = words(card_foot(
            &t,
            Some("note/a-branch-with-a-long-name"),
            24,
            now,
            &Theme::DARK,
        ));
        assert!(long.ends_with("…  no PR") && width(&long) == 24, "{long}");
    }

    #[test]
    fn a_merged_tabs_card_says_merged_at_its_foot_while_it_works_again() {
        let words = |t: &TabModel| -> String {
            card_foot(t, None, 50, 0, &Theme::DARK)
                .iter()
                .map(|s| s.content.to_string())
                .collect()
        };
        let mut t = tab(1, "work");
        t.state = TabState::Working;
        t.pr = Some(12345);
        t.merge = Some(model::MergeState::Merged);
        assert!(words(&t).contains("#12345 merged"), "{}", words(&t));
        t.landed_on = Some(("abc1234".into(), "main".into()));
        assert!(words(&t).contains("landed abc1234"), "{}", words(&t));
    }

    /// The tabs board 3 draws: one waiting on a question, two working,
    /// one idle and one landing.
    fn board_3() -> Mission {
        use crate::agent::{Doing, Wait, WaitKind};
        let now = rules().now_secs();
        let mut asks = tab(1, "relay images");
        asks.state = TabState::Waiting;
        asks.since = Some(now - 240);
        asks.ask = Some(Wait {
            kind: WaitKind::Question,
            tool: "AskUserQuestion".into(),
            header: "Layout".into(),
            words: "Which layout should the cards use?".into(),
            options: vec!["Cards".into(), "Rows".into()],
            details: vec![String::new(), "one line a tab, as the sidebar".into()],
            questions: 1,
        });
        asks.turn = Some(crate::sidebar::claude::Turn {
            prompt: "lay out the cards".into(),
            before: Some("Two layouts fit the board.".into()),
            ..Default::default()
        });
        asks.checks = Some(crate::facts::Checks {
            pass: 12,
            fail: 1,
            pending: 0,
        });
        asks.pr = Some(7);
        let mut working = tab(2, "summaries");
        working.state = TabState::Working;
        working.since = Some(now - 120);
        working.summary = Some("Wrote the summary module.".into());
        working.doing = Some(Doing {
            tool: "Bash".into(),
            arg: "cargo test --lib mission".into(),
            since: now - 60,
            call: "c".into(),
        });
        working.size = Some((10, 2));
        working.round = 2;
        let mut other = tab(3, "docs");
        other.state = TabState::Working;
        let mut idle = tab(4, "quiet one");
        idle.since = Some(now - 7200);
        idle.summary = Some("Fixed the flaky test.".into());
        let mut landing = tab(5, "landing one");
        landing.landing = Some(crate::facts::Landing {
            holding: false,
            line: 2,
            method: crate::facts::Method::Direct,
        });
        let mut m = mission(vec![asks, working, other, idle, landing], Vec::new());
        m.snap.screens.insert(
            TabId(2),
            crate::mission::Screen {
                lines: (1..=40)
                    .map(|n| vec![Span::raw(format!("line {n}"))])
                    .collect::<Vec<_>>()
                    .into(),
                branch: Some("note/summaries".into()),
                options: Vec::new(),
                question: String::new(),
                more: Vec::new(),
            },
        );
        m
    }

    #[test]
    fn a_card_waiting_for_a_slot_shows_its_mark_how_long_and_its_place() {
        use crate::slots::{Hold, Kind, TabSlot};
        let now = rules().now_secs();
        let mut m = board_3();
        let slot = |hold, place| TabSlot {
            kind: Kind::Build,
            hold,
            place,
            since: now - 20,
            command: "cargo build --release".into(),
        };
        m.snap.tabs[1].slot = Some(slot(Hold::Waiting, 2));
        m.snap.tabs[2].slot = Some(TabSlot {
            kind: Kind::Tests,
            ..slot(Hold::Holding { index: 0, cap: 2 }, 0)
        });
        let (lines, _) = screen(&m, 160, 60);
        let text = texts(&lines);
        let now_row = text
            .iter()
            .find(|l| l.contains("cargo test --lib mission"))
            .unwrap_or_else(|| panic!("{text:#?}"));
        assert!(now_row.contains("◌ Bash"), "{text:#?}");
        // How long it has waited, rather than how long the call has run (1m).
        assert!(now_row.contains("<1m"), "how long it has waited: {text:#?}");
        assert!(
            text.iter()
                .any(|l| l.contains("waits for a build slot · 2nd")),
            "{text:#?}"
        );
        assert!(
            text.iter().any(|l| l.contains("test slot 1 of 2")),
            "{text:#?}"
        );
    }

    #[test]
    fn the_tabs_are_cards_under_their_groups_labels_and_a_shelf_under_them() {
        let mut m = board_3();
        m.cursor = 1;
        let (lines, hits) = screen(&m, 160, 60);
        let text = texts(&lines);
        let row = |has: &str| {
            text.iter()
                .position(|l| l.contains(has))
                .unwrap_or_else(|| panic!("{has}: {text:#?}"))
        };
        // The header ends with how many tabs there are and how many need
        // you, in place of the counts' chips.
        assert!(text[0].ends_with("5 tabs · 1 needs you"), "{text:#?}");
        // Each group a label with its count at the right edge, no frame
        // round it, over closed cards whose edges are the plain rule, the
        // group's tone left to their marks and state words (board 143).
        let needs = row("NEEDS YOU");
        assert!(
            text[needs].ends_with('1') && width(&text[needs]) == 159,
            "{text:#?}"
        );
        let working = row("WORKING");
        assert!(text[working].ends_with('2'), "{text:#?}");
        // A working card shows its review loop's round among its chips.
        row("round 2");
        let edge_of = |y: usize, corner: char| {
            lines[y]
                .spans
                .iter()
                .find(|s| s.content.contains(corner))
                .unwrap_or_else(|| panic!("{corner} on {y}: {text:#?}"))
                .style
                .fg
        };
        assert_eq!(edge_of(needs + 1, '╭'), Some(kit::border(&Theme::DARK)));
        assert!(
            text[needs + 1].starts_with(" ╭ ● 1 relay images ─"),
            "{text:#?}"
        );
        // The chosen card's edge alone in the accent, its rows unfilled,
        // its top edge an accent bar with its name dark on it.
        assert_eq!(
            edge_of(working + 1, '╭'),
            Some(Tone::Accent.fg(&Theme::DARK))
        );
        let bar = &lines[working + 1].spans;
        let name = bar
            .iter()
            .find(|s| s.content.contains("summaries"))
            .unwrap_or_else(|| panic!("{text:#?}"));
        assert_eq!(name.style.bg, Some(Tone::Accent.fg(&Theme::DARK)));
        assert_ne!(name.style.fg, Some(Tone::Accent.fg(&Theme::DARK)));
        assert_eq!(
            lines[working + 1]
                .spans
                .iter()
                .rfind(|s| s.content.contains('╮'))
                .and_then(|s| s.style.fg),
            Some(kit::border(&Theme::DARK)),
            "the card beside it the plain rule"
        );
        let chosen_shade = kit::Surface::Chosen.color(&Theme::DARK);
        assert!(
            lines[working + 1..working + 6]
                .iter()
                .all(|l| l.fill.is_none()
                    && l.spans.iter().all(|s| s.style.bg != Some(chosen_shade))),
            "{text:#?}"
        );
        // The waiting card: how long on its edge, its question word for
        // word under its kind, its options with no numbers, and why it asked.
        assert!(text[needs + 1].contains("waiting 4m"), "{text:#?}");
        assert!(text[row("QUESTION · LAYOUT")].starts_with(" │ "));
        row("Which layout should the cards use?");
        let cards = row("Cards");
        assert!(
            text[cards].contains("Cards") && !text[cards].trim_end().ends_with(" 1"),
            "{text:#?}"
        );
        assert!(!text[row("Rows")].trim_end().ends_with(" 2"), "{text:#?}");
        // An option's description under it, as the prompt shows it.
        assert_eq!(row("one line a tab, as the sidebar"), row("Rows") + 1);
        row("BEFORE IT ASKED");
        row("Two layouts fit the board.");
        // No branch known, its checks alone at its foot, over its bottom edge.
        let checks = row("✕ 1 of 13");
        assert!(text[checks].starts_with(" │ ✕ 1 of 13"), "{text:#?}");
        assert!(text[checks + 1].starts_with(" ╰"), "{text:#?}");
        // The working card: this turn, then the call it is on and for how
        // long, then its chips, and its branch with no PR at its foot.
        assert!(text[working + 1].contains("working 2m"), "{text:#?}");
        row("THIS TURN");
        row("Wrote the summary module.");
        let now_line = row("cargo test --lib mission");
        assert!(text[now_line].contains("Bash") && text[now_line].contains("1m"));
        row("+10 −2");
        let foot = row("note/summaries");
        assert!(text[foot].contains("note/summaries  no PR"), "{text:#?}");
        // Each row of cards as tall as its tallest holds: the working
        // cards end at their chips, shorter than the one that asks.
        assert_eq!(foot, row("+10 −2") + 1, "{text:#?}");
        assert!(foot + 1 - working < working - 1 - needs, "{text:#?}");
        // Its screen shows only once s asks for it.
        assert!(!text.iter().any(|l| l.contains("line 40")));
        m.card_screen = Some((TabId(2), 1));
        let shown = texts(&screen(&m, 160, 60).0);
        assert!(shown.iter().any(|l| l.contains("line 40")), "{shown:#?}");
        // Every other stage is the shelf, a line a tab under the cards.
        let landing = row("LANDING");
        assert!(landing > foot);
        assert!(text[landing + 1].contains("landing one"));
        assert!(
            text[landing + 1].contains("2nd in line to land"),
            "{text:#?}"
        );
        let idle = row("IDLE");
        assert!(text[idle + 1].contains("quiet one") && text[idle + 1].contains("2h"));
        assert!(
            text[idle + 1].contains("Fixed the flaky test."),
            "{text:#?}"
        );
        // Each card and line is a click away, the shelf's too.
        for i in 0..5 {
            assert!(hits.iter().any(|h| h.spot == Spot::Index(i)), "{i}");
        }
    }

    #[test]
    fn a_command_too_long_for_its_card_is_never_answered_from_it() {
        let mut m = board_3();
        let long: Vec<String> = (1..=12).map(|n| format!("echo step {n}")).collect();
        let ask = crate::agent::Wait {
            kind: crate::agent::WaitKind::Permission,
            tool: "Bash".into(),
            header: String::new(),
            words: long.join("\n"),
            options: Vec::new(),
            details: Vec::new(),
            questions: 0,
        };
        assert!(ask_fits(&m.snap.tabs[0], None));
        // An edit's path alone is less than what it would change.
        let edit = crate::agent::Wait {
            tool: "Edit".into(),
            words: "/work/src/lib.rs".into(),
            ..ask.clone()
        };
        let mut editing = m.snap.tabs[0].clone();
        editing.ask = Some(edit);
        assert!(!ask_fits(&editing, None));
        // A command keeps every space; one with a character a card can't
        // draw is never answered from it.
        let mut spaced = m.snap.tabs[0].clone();
        spaced.ask = Some(crate::agent::Wait {
            tool: "Bash".into(),
            words: "rm -rf 'old  backup'".into(),
            ..ask.clone()
        });
        assert!(ask_fits(&spaced, None));
        let shown = mission(vec![spaced.clone()], Vec::new());
        let text = texts(&screen(&shown, 160, 40).0);
        assert!(
            text.iter().any(|l| l.contains("rm -rf 'old  backup'")),
            "{text:#?}"
        );
        spaced.ask.as_mut().unwrap().words = "echo\tx".into();
        assert!(!ask_fits(&spaced, None));
        m.snap.tabs[0].ask = Some(ask);
        assert!(!ask_fits(&m.snap.tabs[0], None));
        let text = texts(&screen(&m, 160, 60).0);
        assert!(
            text.iter().any(|l| l.contains("the tab shows all of it")),
            "{text:#?}"
        );
        assert!(!text.iter().any(|l| l.contains("step 12")));
    }

    #[test]
    fn a_long_shelf_scrolls_to_its_chosen_line() {
        let tabs: Vec<TabModel> = (1..=40).map(|n| tab(n, &format!("idle {n}"))).collect();
        let mut m = mission(tabs, Vec::new());
        m.cursor = 39;
        let (lines, hits) = screen(&m, 160, 20);
        let text = texts(&lines);
        assert!(text.iter().any(|l| l.contains("idle 40")), "{text:#?}");
        assert!(hits.iter().any(|h| h.spot == Spot::Index(39)));
        m.cursor = 0;
        let text = texts(&screen(&m, 160, 20).0);
        assert!(text.iter().any(|l| l.contains("IDLE")), "{text:#?}");
    }

    #[test]
    fn a_card_follows_the_question_its_screen_shows_and_its_options() {
        let mut m = board_3();
        m.cursor = 1;
        if let Some(a) = m.snap.tabs[0].ask.as_mut() {
            a.questions = 2;
        }
        m.snap.screens.insert(
            TabId(1),
            crate::mission::Screen {
                options: vec!["Soft".into(), "Vivid".into()],
                question: "Which colors?".into(),
                ..Default::default()
            },
        );
        let text = texts(&screen(&m, 160, 60).0);
        // The second question, as the screen shows it, with the options a
        // number answers there, never the first's.
        assert!(
            text.iter().any(|l| l.contains("Which colors?")),
            "{text:#?}"
        );
        assert!(text.iter().any(|l| l.contains("Vivid")));
        assert!(
            !text
                .iter()
                .any(|l| l.contains("Which layout") || l.contains("Rows"))
        );
    }

    #[test]
    fn a_waiting_card_s_options_have_no_numbers_or_clicks_of_their_own() {
        let m = board_3();
        let (lines, hits) = screen(&m, 160, 60);
        let text = texts(&lines);
        let rows = text.iter().find(|l| l.contains("Rows")).unwrap();
        assert!(!rows.contains(" 2 "), "{rows}");
        assert!(
            !hits.iter().any(|h| matches!(h.spot, Spot::Key(k)
                if matches!(k.code, crate::mux::input::KeyCode::Char(d) if d.is_ascii_digit()))),
            "Enter's menu answers it"
        );
    }

    #[test]
    fn a_tab_with_only_its_background_running_shows_its_last_turn() {
        let mut watching = tab(1, "watching");
        watching.state = TabState::Background;
        watching.background = 1;
        watching.summary = Some("Started the deploy watch.".into());
        let m = mission(vec![watching], Vec::new());
        let text = texts(&screen(&m, 160, 40).0);
        assert!(text.iter().any(|l| l.contains("LAST TURN")), "{text:#?}");
        assert!(!text.iter().any(|l| l.contains("thinking")), "{text:#?}");
    }

    #[test]
    fn a_card_s_foot_is_its_branch_and_checks_with_no_context_meter() {
        let mut t = tab(1, "a tab with quite a long name");
        t.state = TabState::Working;
        t.context = Some(62);
        let mut m = mission(vec![t], Vec::new());
        m.snap.screens.insert(
            TabId(1),
            crate::mission::Screen {
                branch: Some("note/a-branch-named-at-length".into()),
                ..Default::default()
            },
        );
        let text = texts(&screen(&m, 160, 40).0);
        assert!(!text.iter().any(|l| l.contains("ctx ")), "{text:#?}");
        assert!(
            text.iter()
                .any(|l| l.contains("note/a-branch-named-at-length  no PR")),
            "{text:#?}"
        );
        // Its name whole on an edge with room for it, cut only on one
        // without.
        assert!(
            text.iter()
                .any(|l| l.contains("1 a tab with quite a long name  ")),
            "{text:#?}"
        );
        let narrow = texts(&screen(&m, 44, 40).0);
        assert!(
            narrow
                .iter()
                .any(|l| l.contains("1 a tab with quite a long …") && l.contains("working  ╮")),
            "{narrow:#?}"
        );
    }

    #[test]
    fn a_request_that_fits_keeps_every_option_on_its_card() {
        let mut m = board_3();
        if let Some(a) = m.snap.tabs[0].ask.as_mut() {
            // Six lines of question at a card's least width, and three
            // options with a description each.
            a.words = (1..=6)
                .map(|n| format!("line {n} of the question, as long"))
                .collect::<Vec<_>>()
                .join(" ");
            a.options = vec!["First".into(), "Second".into(), "Third".into()];
            a.details = vec![
                "one way".into(),
                "another way".into(),
                "the last way".into(),
            ];
        }
        assert!(ask_fits(&m.snap.tabs[0], None));
        let text = texts(&screen(&m, 125, 60).0);
        let row = |has: &str| {
            text.iter()
                .position(|l| l.contains(has))
                .unwrap_or_else(|| panic!("{has}: {text:#?}"))
        };
        assert!(row("line 6 of the") < row("First"), "{text:#?}");
        assert_eq!(row("the last way"), row("Third") + 1, "{text:#?}");
        // No room left for what it said before asking, so no label of it.
        assert!(
            !text.iter().any(|l| l.contains("BEFORE IT ASKED")),
            "{text:#?}"
        );
        // Its checks still at its foot, under them.
        assert!(row("✕ 1 of 13") > row("the last way"), "{text:#?}");
        // On a screen of 24 rows the card keeps its rows, so the request
        // is still whole on it.
        let short = texts(&screen(&m, 125, 24).0);
        let third = short.iter().position(|l| l.contains("Third")).unwrap();
        assert!(short[third + 1].contains("the last way"), "{short:#?}");
        // With descriptions of two lines each it is more than a card
        // holds, so it isn't answered from the card, which says so.
        if let Some(a) = m.snap.tabs[0].ask.as_mut() {
            a.details = vec!["a description long enough to wrap onto a second line".into(); 3];
        }
        assert!(!ask_fits(&m.snap.tabs[0], None));
        // Away from a card it is still known whole, for a menu that shows
        // the request itself.
        assert!(ask_whole(&m.snap.tabs[0], None));
        let text = texts(&screen(&m, 125, 60).0);
        assert!(
            text.iter().any(|l| l.contains("the tab shows all of it")),
            "{text:#?}"
        );
        // Nor is one whose description has a second paragraph the card
        // would cut.
        if let Some(a) = m.snap.tabs[0].ask.as_mut() {
            a.words = "Which one?".into();
            a.details = vec![
                "Uses the new layout.\n\nRemoves the saved one.".into(),
                String::new(),
                String::new(),
            ];
        }
        assert!(!ask_fits(&m.snap.tabs[0], None));
    }

    #[test]
    fn a_scroll_bar_takes_the_last_column_and_the_cards_end_before_it() {
        let tabs: Vec<TabModel> = (1..=9)
            .map(|n| {
                let mut t = tab(n, &format!("work {n}"));
                t.state = TabState::Working;
                t
            })
            .collect();
        let mut m = mission(tabs, Vec::new());
        m.snap.rules.scroll_bars = true;
        // Three rows of cards on a screen with room for two.
        let text = texts(&screen(&m, 125, 20).0);
        let tops: Vec<&String> = text.iter().filter(|l| l.contains('╭')).collect();
        assert!(!tops.is_empty(), "{text:#?}");
        for top in tops {
            assert_eq!(top.matches('╭').count(), 3, "{text:#?}");
            assert_eq!(top.matches('╮').count(), 3, "{text:#?}");
            let edge = top.rfind('╮').map(|i| width(&top[..i]));
            assert_eq!(edge, Some(123), "the bar's column clear: {text:#?}");
        }
        // With all of it on the screen, they start under their label and
        // end at the screen's edge.
        let text = texts(&screen(&m, 125, 60).0);
        let top = text.iter().find(|l| l.contains('╭')).unwrap();
        assert!(top.starts_with(" ╭") && width(top) == 125, "{text:#?}");
    }

    #[test]
    fn only_what_needs_you_and_what_works_are_cards_and_the_rest_the_shelf() {
        let now = rules().now_secs();
        let mut finished = tab(1, "full titles");
        finished.state = TabState::Done;
        finished.since = Some(now - 60);
        finished.summary = Some("Found why two tests fail.".into());
        let mut reviewing = tab(2, "review round");
        reviewing.state = TabState::Working;
        reviewing.loop_skill = Some("review".into());
        let mut monitoring = tab(3, "fork parity");
        monitoring.state = TabState::Background;
        monitoring.monitors = vec!["fork parity".into()];
        let mut shell = tab(4, "a shell");
        shell.claude = None;
        let idle = tab(5, "quiet");
        let m = mission(
            vec![finished, reviewing, monitoring, shell, idle],
            Vec::new(),
        );
        let text = texts(&screen(&m, 160, 60).0);
        let row = |has: &str| {
            text.iter()
                .position(|l| l.contains(has))
                .unwrap_or_else(|| panic!("{has}: {text:#?}"))
        };
        // A finished tab is a card under Needs you: its last turn, done.
        let needs = row("NEEDS YOU");
        assert!(
            text[needs + 1].starts_with(" ╭ ✓ 1 full titles  ")
                && text[needs + 1].contains("done 1m"),
            "{text:#?}"
        );
        assert_eq!(row("LAST TURN"), needs + 3, "{text:#?}");
        // A review loop's tab and one watching a monitor count as Working,
        // with no section of their own.
        let working = row("WORKING");
        assert!(text[working].ends_with('2'), "{text:#?}");
        assert!(
            text[working + 1].contains("2 review round")
                && text[working + 1].contains("3 fork parity"),
            "{text:#?}"
        );
        assert!(
            !text
                .iter()
                .any(|l| l.contains("REVIEW LOOP") || l.contains("MONITORING")),
            "{text:#?}"
        );
        // An idle tab and one with no Claude are lines on the shelf, the
        // shell's saying where it is.
        let cards = text.iter().filter(|l| l.contains('╭')).count();
        assert_eq!(cards, 2, "{text:#?}");
        let idle = row("IDLE");
        assert!(text[idle + 1].contains("quiet"), "{text:#?}");
        let other = row("OTHER");
        assert!(other > idle, "{text:#?}");
        assert!(
            text[other + 1].contains("a shell") && text[other + 1].contains("/work"),
            "{text:#?}"
        );
        // Every stage is a group of cards or on the shelf's list, so no
        // tab is left out.
        for stage in model::Stage::ALL {
            assert!(
                card_group(stage).is_some() || SHELF.contains(&stage),
                "{stage:?}"
            );
        }
        // A tab whose Claude works while its build fails is a Working
        // card; idle, it is a line under Build failing.
        let mut failing = tab(7, "red build");
        failing.pr = Some(12345);
        failing.pr_state = Some(crate::facts::PrState::Open);
        failing.checks = Some(crate::facts::Checks {
            pass: 1,
            fail: 1,
            pending: 0,
        });
        let mut fixing = failing.clone();
        fixing.state = TabState::Working;
        let mut both = mission(vec![failing.clone()], Vec::new());
        both.snap.rules.build_failing = true;
        assert!(on_shelf_tab(&failing, &both.snap.rules));
        assert!(!on_shelf_tab(&fixing, &both.snap.rules));
        both.snap.tabs = vec![fixing];
        let fixed = texts(&screen(&both, 160, 40).0);
        assert!(
            fixed.iter().any(|l| l.contains("WORKING"))
                && fixed
                    .iter()
                    .any(|l| l.contains("╭") && l.contains("7 red build"))
                && !fixed.iter().any(|l| l.contains("BUILD FAILING")),
            "{fixed:#?}"
        );
        // The keys move through them in that order.
        let g = grid(&m.snap.tabs, &m.snap.rules, 160, false, false);
        assert_eq!(g.order, vec![0, 1, 2, 4, 3]);
        assert_eq!(g.rows, vec![vec![0], vec![1, 2], vec![3], vec![4]]);
    }

    #[test]
    fn the_tabs_follow_the_sidebar_s_repository_filter() {
        // The server marks the tabs of another repository than the filter's
        // (`sidebar_all_marked`): elsewhere, or with a reminder come due.
        let mut here = tab(1, "here work");
        here.state = TabState::Waiting;
        let mut away = tab(2, "away work");
        away.state = TabState::Waiting;
        away.elsewhere = true;
        let mut also = tab(3, "also away");
        also.elsewhere = true;
        let mut due = tab(4, "due elsewhere");
        due.outside_filter = true;
        due.from_repo = Some("api".into());
        let mut m = mission(vec![here, away, also, due], Vec::new());
        m.snap.repo_filter = Some("app".into());
        let text = texts(&screen(&m, 160, 60).0);
        assert!(text[0].contains("Filtered to app"), "{text:#?}");
        assert!(text.iter().any(|l| l.contains("here work")), "{text:#?}");
        // The other repository's tabs folded under one line with their
        // count, a waiting one among them, at the foot.
        let other = text
            .iter()
            .position(|l| l.contains("OTHER REPOS"))
            .expect("Other repos");
        assert!(text[other].trim_end().ends_with('2'), "{text:#?}");
        assert!(
            !text
                .iter()
                .any(|l| l.contains("away work") || l.contains("also away")),
            "{text:#?}"
        );
        // The reminder come due elsewhere above it.
        let due_at = text
            .iter()
            .position(|l| l.contains("due elsewhere"))
            .expect("the reminder");
        assert!(due_at < other, "{text:#?}");
        assert!(text[due_at].contains("api ·"), "{text:#?}");
        // The fold one place the keys rest on, its first tab standing for it.
        let g = grid(&m.snap.tabs, &m.snap.rules, 160, false, true);
        assert_eq!(g.order, vec![0, 3, 1]);
        // Opened, its tabs are lines of their own.
        m.other_repos_open = true;
        let text = texts(&screen(&m, 160, 60).0);
        assert!(
            text.iter().any(|l| l.contains("away work"))
                && text.iter().any(|l| l.contains("also away")),
            "{text:#?}"
        );
        // With no filter, every tab is where its state puts it.
        let plain = mission(vec![tab(1, "here work"), tab(2, "away work")], Vec::new());
        let text = texts(&screen(&plain, 160, 60).0);
        assert!(
            !text[0].contains("Filtered") && !text.iter().any(|l| l.contains("OTHER REPOS")),
            "{text:#?}"
        );
        assert!(text.iter().any(|l| l.contains("away work")), "{text:#?}");
    }

    #[test]
    fn a_landing_tab_s_card_wears_its_way_s_chip() {
        let tabs: Vec<TabModel> = (1..=3)
            .map(|n| {
                let mut t = tab(n, &format!("land {n}"));
                t.state = TabState::Working;
                t.landing = Some(crate::facts::Landing {
                    holding: n == 1,
                    line: n,
                    method: crate::facts::Method::Pr,
                });
                t.way = Some(crate::repos::Way::SwitchboardQueue);
                t
            })
            .collect();
        let m = mission(tabs, Vec::new());
        let text = texts(&screen(&m, 240, 60).0);
        assert!(
            text.iter().any(|l| l.contains("Switchboard's queue")),
            "{text:#?}"
        );
    }

    #[test]
    fn the_cards_fill_any_width_and_give_way_in_board_45_s_order() {
        let mut tabs: Vec<TabModel> = (1..=5)
            .map(|n| {
                let mut t = tab(n, &format!("work {n}"));
                t.state = TabState::Working;
                t.size = Some((3, 1));
                t.phase = Some("tests".into());
                t
            })
            .collect();
        let mut idle = tab(9, "quiet");
        idle.summary = Some("Answered the question about the layout.".into());
        tabs.push(idle);
        let mut m = mission(tabs, Vec::new());
        m.cursor = 5;
        for (cols, across) in [(120, 2), (160, 3), (240, 4)] {
            let (lines, _) = screen(&m, cols, 80);
            let text = texts(&lines);
            let first = text.iter().position(|l| l.contains("work 1")).unwrap();
            // Each card the kit's, closed: a corner each on the row of
            // their top edges, the first under its label's first letter
            // and the last ending at the screen's edge.
            let bars: Vec<usize> = text[first]
                .char_indices()
                .filter(|(_, c)| *c == '╭')
                .map(|(i, _)| width(&text[first][..i]))
                .collect();
            assert_eq!(bars.len(), across, "{cols}: {text:#?}");
            assert_eq!(bars[0], 1, "{cols}: {text:#?}");
            assert!(
                text[first].ends_with('╮') && width(&text[first]) == cols,
                "{cols}: {text:#?}"
            );
            // Equal shares of the width: every card as wide, give or take
            // what rounding leaves.
            let edges: Vec<usize> = bars.windows(2).map(|w| w[1] - w[0]).collect();
            if let (Some(least), Some(most)) = (edges.iter().min(), edges.iter().max()) {
                assert!(most - least <= 1, "{cols}: {edges:?}");
            }
            let label = text.iter().position(|l| l.contains("WORKING")).unwrap();
            assert_eq!(width(&text[label]), cols - 1, "{cols}");
            assert!(text[label].ends_with('5'));
            // The chips under Now go below 160 columns; the shelf keeps its
            // summaries.
            let chips = text.iter().any(|l| l.contains("+3 −1"));
            assert_eq!(chips, cols >= 160, "{cols}: {text:#?}");
            assert!(
                text.iter()
                    .any(|l| l.contains("quiet") && l.contains("Answered")),
                "{cols}: {text:#?}"
            );
        }
        // Each row of cards a row the keys move through, each shelf line one.
        let g = grid(&m.snap.tabs, &m.snap.rules, 160, false, false);
        assert_eq!(g.rows, vec![vec![0, 1, 2], vec![3, 4], vec![5]]);
        // With room for one card, the shelf folds to its label until Enter
        // on it opens it.
        let g = grid(&m.snap.tabs, &m.snap.rules, 60, false, false);
        assert_eq!(g.rows.len(), 6);
        let (lines, _) = screen(&m, 60, 120);
        let text = texts(&lines);
        assert!(text.iter().any(|l| l.contains("IDLE")));
        assert!(!text.iter().any(|l| l.contains("quiet")), "{text:#?}");
        m.shelf_open = true;
        let text = texts(&screen(&m, 60, 120).0);
        assert!(text.iter().any(|l| l.contains("quiet")), "{text:#?}");
    }

    #[test]
    fn links_in_a_card_show_as_their_names() {
        assert_eq!(
            unlinked(
                "Closed [ABC-2204](https://linear.app/acme/issue/ABC-2204/old) after [#4321](https://github.com/acme/app/pull/4321), see <https://acme.slack.com/archives/D0/p1> and https://linear.app/acme/issue/abc-7/x."
            ),
            "Closed ABC-2204 after #4321, see acme.slack.com and ABC-7."
        );
    }
}

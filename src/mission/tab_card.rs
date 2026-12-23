//! One tab's card on the Tabs view (`tabs_view`): its top edge's state
//! and how long, what it is doing or the question it waits on with its
//! options (answerable from the card while it fits), its last turn, and
//! its foot (its branch, its checks and how long the tab has been open).

use ratatui::style::{Color, Style};
use ratatui::text::Span;

use super::Mission;
use super::described::{Entry, Paragraph, Words, tab_mark, words};
use super::render::*;
use super::tabs_view::*;
use crate::sidebar::model::{self, Rules, TabModel, TabState};
use crate::sidebar::text::{self, Badge, width};
use crate::ui::Theme;
use crate::ui::kit::{self, Col, Mark, Tone};
use crate::ui::when::{self, Said};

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
    pub(crate) w: usize,
    /// The most rows it may take.
    pub(crate) h: usize,
    pub(crate) chosen: bool,
    pub(crate) hovered: bool,
    /// Whether the chips under Now have room.
    pub(crate) chips: bool,
    pub(crate) screen: Option<&'a super::Screen>,
    /// Whether it shows its screen (`s`).
    pub(crate) shows_screen: bool,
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

/// What a working tab is on now: its tool, what it was given, and for how
/// long.
fn now_words(tab: &TabModel, r: &Rules) -> (String, String, String) {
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
    (tool, arg, how_long)
}

/// A working tab's chips: its slot, its way to land, its phase, its review
/// round and its diff's size.
fn doing_chips(tab: &TabModel, theme: &Theme) -> Vec<Span<'static>> {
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
    chips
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
    let waiting = tab.slot.as_ref().filter(|s| s.waiting());
    let (tool, arg, how_long) = now_words(tab, r);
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
        let chips = doing_chips(tab, theme);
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
    pub(crate) fn height(&self) -> usize {
        4 + self.lines.len() + usize::from(!self.tight)
    }

    /// The card `rows` tall, as the kit's card: the foot on its last row
    /// inside, whatever its lines leave clear over it.
    pub(crate) fn drawn(self, rows: usize) -> Vec<Vec<Span<'static>>> {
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

/// A tab as data, for a native client's window (`described`): its card, by
/// what its Claude is doing, or its line on the shelf.
pub(super) fn entry(tab: &TabModel, at: i64, card: bool, m: &Mission) -> Entry {
    let (r, theme) = (&m.snap.rules, &m.snap.theme);
    let color = tab.color.map(Color::from).unwrap_or(theme.bright);
    let one = |text: &str, style| words(&[Span::styled(text.to_string(), style)]);
    let mark = tab_mark(tab, m);
    let dim = Tone::Dim.style(theme);
    let mut lead = vec![mark];
    lead.extend(one(&tab.index.to_string(), bold(color)));
    if !card {
        lead.extend(one(&tab.name, Tone::Text.style(theme)));
        let mut body = words(
            &tab.way
                .map(|w| kit::way_chip(w.chip(), false, theme))
                .unwrap_or_default(),
        );
        body.extend(one(&shelf_words(tab, r), dim));
        return Entry {
            at,
            lead,
            right: one(&shelf_when(tab, r), dim),
            body: vec![Paragraph {
                label: None,
                words: body,
            }],
            ..Entry::default()
        };
    }
    lead.extend(one(&card_name(tab), bold(theme.bright)));
    if model::by_hand(tab, r).is_some() {
        lead.extend(words(&kit::chip(model::BY_YOU, Tone::Dim, false, theme)));
    }
    let state = Mark::of_badge(model::badge_state(tab, r)).look().1;
    let screen = m.snap.screens.get(&tab.id);
    let shows_screen = tab.claude.is_none()
        || m.card_screen == Some((tab.id, m.cursor)) && m.cursor == at as isize;
    let mut body = Vec::new();
    let mut say = |label: Option<(&str, Tone)>, words: Vec<Words>| {
        let label = label.map(|(text, tone)| one(text, tone.style(theme)));
        body.push(Paragraph {
            label: label.and_then(|l| l.into_iter().next()),
            words,
        });
    };
    let text = Tone::Text.style(theme);
    if shows_screen {
        let lines = screen.map_or(&[][..], |s| &s.lines[..]);
        for line in &lines[lines.len().saturating_sub(CARD_H - 5)..] {
            say(None, words(line));
        }
    } else {
        match tab.state {
            TabState::Waiting => {
                let (kind, asked, options) = ask_words(tab, screen);
                say(Some((&kind, Tone::Needs)), one(&asked, text));
                if !ask_whole(tab, screen) {
                    say(None, one("the tab shows all of it", dim));
                }
                for (option, detail, _) in options.iter().take(9) {
                    let mut said = one(&format!("· {option}"), text);
                    if !detail.trim().is_empty() {
                        said.extend(one(&format!("  {detail}"), dim));
                    }
                    say(None, said);
                }
                let before = tab.turn.as_ref().and_then(|t| t.before.as_deref());
                let before = before.map(|b| unlinked(&text::plain(b)));
                if let Some(before) = before.filter(|b| !b.is_empty()) {
                    say(Some(("Before it asked", Tone::Dim)), one(&before, dim));
                }
            }
            TabState::Working => {
                let prompt = tab.turn.as_ref().map(|t| unlinked(&text::plain(&t.prompt)));
                let turn = match (&tab.summary, prompt) {
                    (Some(summary), _) => one(summary, text),
                    (None, Some(prompt)) => one(&format!("› {prompt}"), dim),
                    (None, None) => Vec::new(),
                };
                if !turn.is_empty() {
                    say(Some(("This turn", Tone::Dim)), turn);
                }
                let (tool, arg, since) = now_words(tab, r);
                let mut now = one(&tool, Tone::Text.bold(theme));
                for part in [arg, since].iter().filter(|p| !p.is_empty()) {
                    now.extend(one(&format!("  {part}"), dim));
                }
                say(Some(("Now", Tone::Working)), now);
            }
            _ => {
                let tone = match tab.state {
                    TabState::Done => Tone::Done,
                    _ => Tone::Dim,
                };
                let said = match turn_words(tab) {
                    Some(said) => one(&said, text),
                    None => one(
                        &tab.path
                            .as_ref()
                            .map(crate::paths::tilde)
                            .unwrap_or_default(),
                        dim,
                    ),
                };
                say(Some(("Last turn", tone)), said);
                say(None, one(&model::state_words(tab, r), dim));
            }
        }
        for line in pr_lines(tab, CARD_W - 4, theme).iter().skip(2) {
            say(None, words(line));
        }
    }
    let mut foot = Vec::new();
    if let Some(branch) = screen.and_then(|s| s.branch.as_deref()) {
        foot.extend(one(&format!("{branch}  "), dim));
    }
    foot.extend(match tab.prs.len() {
        0 => words(&checks_words(tab, theme)),
        n => one(&format!("{n} PRs"), dim),
    });
    if tab.state == TabState::Working && !shows_screen {
        foot.extend(words(&doing_chips(tab, theme)));
    }
    Entry {
        at,
        lead,
        right: one(&state_for(tab, r), state.style(theme)),
        body,
        foot,
        ..Entry::default()
    }
}

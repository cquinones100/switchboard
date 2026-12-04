//! A change's lines side by side, split from reading.rs: the old side at
//! the left and the new beside it, as the reading column draws a change
//! where it is `SIDE_BY_SIDE` wide and diff_side_by_side is on, with the
//! lines chosen lit.

use ratatui::style::Style;
use ratatui::text::Span;

use super::reading::{HunkLine, with_colors};
use crate::highlight::Hl;
use switchboard_ui::Theme;
use switchboard_ui::kit::{Surface, Tone};

/// A row side by side: its spans, the new and the old line it is at, and
/// whether the old side and the new hold their line's text there rather
/// than padding past its end.
pub(super) type SideRow = (
    Vec<Span<'static>>,
    Option<usize>,
    Option<usize>,
    (bool, bool),
);

/// A hunk's lines side by side, as the Diff view shows a change: the old
/// side at the left and the new at the right, each line beside the one it
/// became (`sides::align`), the words that changed in the stronger shade,
/// a line only one side has facing a gap, a long line going on in rows
/// under it, the code in its `colors` where they are known. Each row with
/// the new and the old line it is at; a missing newline at the end said
/// under its line, across both. The lines `lit` names (the new side's
/// or the old's, by number) are on the chosen surface instead.
#[allow(clippy::type_complexity)]
pub(super) fn side_by_side(
    lines: &[HunkLine],
    colors: Option<&[(Option<Vec<Hl>>, Option<Vec<Hl>>)]>,
    lit: &[(bool, usize)],
    cols: usize,
    (old_bg, old_word, new_bg, new_word): (
        ratatui::style::Color,
        ratatui::style::Color,
        ratatui::style::Color,
        ratatui::style::Color,
    ),
    theme: &Theme,
) -> Vec<SideRow> {
    use crate::sides::{Kind, align};
    type Colors = Vec<Option<ratatui::style::Color>>;
    let mut old: Vec<(usize, String, Colors)> = Vec::new();
    let mut new: Vec<(usize, String, Colors)> = Vec::new();
    // Each side's lines as the patch has them, tabs unexpanded, so a
    // tab turned to spaces still reads as a change.
    let (mut old_raw, mut new_raw): (Vec<&str>, Vec<&str>) = (Vec::new(), Vec::new());
    // Which sides end without a newline, from the line before each marker.
    let mut no_newline = (false, false);
    let mut before = ' ';
    for (i, (mark, text, o, n)) in lines.iter().enumerate() {
        let runs = colors.and_then(|c| c.get(i));
        let (old_text, old_colors) = with_colors(text, runs.and_then(|r| r.0.as_ref()));
        let (new_text, new_colors) = with_colors(text, runs.and_then(|r| r.1.as_ref()));
        if matches!(mark, '-' | ' ') {
            old.push((o.unwrap_or(0), old_text, old_colors));
            old_raw.push(text);
        }
        if matches!(mark, '+' | ' ') {
            new.push((n.unwrap_or(0), new_text, new_colors));
            new_raw.push(text);
        }
        if *mark == '\\' {
            no_newline.0 |= before != '+';
            no_newline.1 |= before != '-';
        }
        before = *mark;
    }
    let texts = |side: &[(usize, String, Colors)]| {
        side.iter().map(|(_, t, _)| t.clone()).collect::<Vec<_>>()
    };
    let half = cols.saturating_sub(1) / 2;
    let room = half.saturating_sub(6).max(1);
    let sunken = Surface::Sunken.color(theme);
    let faint = Tone::Faint.style(theme);
    let text_style = Tone::Text.style(theme);
    // One side of a row: its rows of spans, each `half` wide.
    #[allow(clippy::type_complexity)]
    let side = |line: Option<(usize, &str, &[std::ops::Range<usize>], &Colors)>, bg, strong| {
        let Some((number, text, words, colors)) = line else {
            return vec![vec![Span::styled(
                " ".repeat(half),
                Style::new().bg(sunken),
            )]];
        };
        let mut out: Vec<Vec<Span<'static>>> = Vec::new();
        let mut piece: Vec<(char, bool, Option<ratatui::style::Color>)> = Vec::new();
        let mut used = 0;
        let mut pieces: Vec<Vec<(char, bool, Option<ratatui::style::Color>)>> = Vec::new();
        for (at, c) in text.char_indices() {
            let w = crate::sides::char_width(c);
            if used + w > room && used > 0 {
                pieces.push(std::mem::take(&mut piece));
                used = 0;
            }
            let color = colors.get(at).copied().flatten();
            piece.push((c, words.iter().any(|r| r.contains(&at)), color));
            used += w;
        }
        pieces.push(piece);
        for (k, chars) in pieces.into_iter().enumerate() {
            let num = if k == 0 {
                number.to_string()
            } else {
                String::new()
            };
            let mut spans = vec![Span::styled(format!("{num:>5} "), faint.bg(bg))];
            let mut run = String::new();
            let (mut lit, mut color) = (false, None);
            let mut width = 0;
            let style = |lit: bool, color: Option<ratatui::style::Color>| {
                let s = text_style.bg(if lit { strong } else { bg });
                color.map_or(s, |c| s.fg(c))
            };
            for (c, w, here) in chars {
                if (w, here) != (lit, color) && !run.is_empty() {
                    spans.push(Span::styled(std::mem::take(&mut run), style(lit, color)));
                }
                (lit, color) = (w, here);
                width += crate::sides::char_width(c);
                run.push(c);
            }
            if !run.is_empty() {
                spans.push(Span::styled(run, style(lit, color)));
            }
            spans.push(Span::styled(
                " ".repeat(room.saturating_sub(width)),
                Style::new().bg(bg),
            ));
            out.push(spans);
        }
        out
    };
    let mut rows = Vec::new();
    for row in align(&texts(&old), &texts(&new)) {
        let alike = match (row.old, row.new) {
            (Some(o), Some(n)) => old_raw[o] == new_raw[n],
            _ => false,
        };
        let kind = match row.kind {
            Kind::Same if !alike => Kind::Changed,
            kind => kind,
        };
        let (left_bg, right_bg) = match kind {
            Kind::Same => (sunken, sunken),
            Kind::Changed => (old_bg, new_bg),
            Kind::Removed => (old_bg, sunken),
            Kind::Added => (sunken, new_bg),
        };
        let chosen = Surface::Chosen.color(theme);
        let is_lit = |new_side: bool, at: Option<usize>, side: &[(usize, String, Colors)]| {
            at.is_some_and(|i| lit.contains(&(new_side, side[i].0)))
        };
        let left_bg = if is_lit(false, row.old, &old) {
            chosen
        } else {
            left_bg
        };
        let right_bg = if is_lit(true, row.new, &new) {
            chosen
        } else {
            right_bg
        };
        let left_line = row.old.map(|i| {
            let (number, text, colors) = &old[i];
            (*number, text.as_str(), row.old_words.as_slice(), colors)
        });
        let right_line = row.new.map(|i| {
            let (number, text, colors) = &new[i];
            (*number, text.as_str(), row.new_words.as_slice(), colors)
        });
        let left = side(left_line, left_bg, old_word);
        let right = side(right_line, right_bg, new_word);
        let blank = |bg| vec![Span::styled(" ".repeat(half), Style::new().bg(bg))];
        for k in 0..left.len().max(right.len()) {
            let mut spans = left.get(k).cloned().unwrap_or_else(|| blank(left_bg));
            spans.push(Span::styled("│", faint));
            spans.extend(right.get(k).cloned().unwrap_or_else(|| blank(right_bg)));
            let real = (
                row.old.is_some() && k < left.len(),
                row.new.is_some() && k < right.len(),
            );
            let at = (row.new.map(|i| new[i].0), row.old.map(|i| old[i].0));
            rows.push((spans, at.0, at.1, real));
        }
    }
    let side = match no_newline {
        (true, false) => "the old side: ",
        (false, true) => "the new side: ",
        _ => "",
    };
    if no_newline != (false, false) {
        let text = format!("      ⏎ {side}no newline at end of file");
        rows.push((vec![Span::styled(text, faint)], None, None, (false, false)));
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_lit_side_by_side_is_lit_on_both_its_sides() {
        let theme = switchboard_ui::Theme::DARK;
        let lines: Vec<HunkLine> = vec![
            ('-', "let a = 1;".into(), Some(4), None),
            ('+', "let a = 2;".into(), None, Some(4)),
            (' ', "done();".into(), Some(5), Some(5)),
        ];
        use ratatui::style::Color;
        let palette = (Color::Red, Color::Red, Color::Green, Color::Green);
        let chosen = Surface::Chosen.color(&theme);
        let rows = side_by_side(&lines, None, &[(false, 4), (true, 4)], 130, palette, &theme);
        // The changed line on one row: the old at the left, the new at the
        // right, both on the chosen surface; the kept line under it isn't.
        let (spans, new, old, _) = &rows[0];
        assert_eq!((*new, *old), (Some(4), Some(4)));
        let divide = spans.iter().position(|s| s.content == "│").unwrap();
        // Each side's number, and the words that didn't change, on it.
        assert_eq!(spans[0].style.bg, Some(chosen));
        assert_eq!(spans[divide + 1].style.bg, Some(chosen));
        assert_eq!(spans[1].content, "let a = ");
        assert_eq!(spans[1].style.bg, Some(chosen));
        assert!(rows[1].0.iter().all(|s| s.style.bg != Some(chosen)));
    }

    #[test]
    fn a_tab_turned_to_spaces_reads_as_changed_and_a_missing_newline_names_its_side() {
        let theme = switchboard_ui::Theme::DARK;
        let lines: Vec<HunkLine> = vec![
            ('-', "\tbuild".into(), Some(1), None),
            ('\\', "no newline at end of file".into(), None, None),
            ('+', "    build".into(), None, Some(1)),
        ];
        use ratatui::style::Color;
        let palette = (Color::Red, Color::Red, Color::Green, Color::Green);
        let rows = side_by_side(&lines, None, &[], 130, palette, &theme);
        assert_eq!(rows[0].0[0].style.bg, Some(Color::Red));
        let notice: String = rows[1].0.iter().map(|s| s.content.as_ref()).collect();
        assert!(notice.contains("the old side: no newline"), "{notice}");
    }
}

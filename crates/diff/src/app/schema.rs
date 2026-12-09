//! A chapter's Schema box in the Story view, as boards 208 to 210 draw
//! its tables and boards 217 and 219 its box (the box itself is
//! reading.rs's, its count on the top edge from `schema_count`), before
//! the chapter's files: a table per entity, headed with its
//! name and whether the change adds, changes or drops it, each column with
//! its type, constraints and why (added green, dropped red, what no hunk
//! states "not shown", a column with no reason "no reason given" in the
//! needs-you tone), each index or unique constraint a row under the
//! columns. Where the column is too narrow for the four, each row's why
//! wraps onto the lines under it rather than being cut.
//!
//! Under the tables, the references as a figure in the plan figure's boxes
//! and arrows (reading.rs's `figure_rows`) laid out by schema.rs's
//! `layout`: a box per table, one no chapter's schema adds dim and marked
//! existing, a dropped one red, an arrow per reference with its columns
//! and on-delete rule, a removed one red, each group of tables joined by
//! references a figure of its own. Where one doesn't lay out or fit, its
//! references are listed instead, as the Markdown copy lists them.

use std::collections::HashSet;

use ratatui::style::Style;
use ratatui::text::Span;

use crate::schema::{self, Entity, NO_REASON, NOT_SHOWN, State};
use switchboard_ui::Theme;
use switchboard_ui::draw::{width, wrap};
use switchboard_ui::kit::{self, Tone};

/// The narrowest a why is laid out beside its row; narrower, it goes under.
const WHY_BESIDE: usize = 28;
/// The widest a column's name, type or constraints are laid out where
/// whole they don't fit.
const NAME_MOST: usize = 24;
const TYPE_MOST: usize = 16;
const CONSTRAINTS_MOST: usize = 34;
/// Where a why under its row starts.
const UNDER: usize = 5;

fn tone_of(state: State) -> Tone {
    match state {
        State::Added => Tone::Done,
        State::Changed => Tone::Text,
        State::Dropped => Tone::Failed,
    }
}

/// `text` padded to `w` columns, cut with "…" where longer.
fn padded(text: &str, w: usize) -> String {
    if width(text) <= w {
        return format!("{text}{}", " ".repeat(w - width(text)));
    }
    let mut out = String::new();
    for c in text.chars() {
        if width(&out) + width(c.encode_utf8(&mut [0; 4])) >= w {
            break;
        }
        out.push(c);
    }
    format!("{out}…{}", " ".repeat(w.saturating_sub(width(&out) + 1)))
}

/// What the Schema box's top edge counts (boards 217 and 219): the tables
/// the chapter changes, and the columns it gives no reason for in the
/// needs-you tone.
pub(super) fn schema_count(entities: &[Entity], theme: &Theme) -> Vec<Span<'static>> {
    let tables = super::reading::counted(entities.len(), "table");
    let mut out = vec![Span::styled(
        format!("{tables} changed"),
        Tone::Dim.style(theme),
    )];
    let no_reason = entities
        .iter()
        .flat_map(|e| &e.columns)
        .filter(|c| c.why.is_empty())
        .count();
    if no_reason > 0 {
        let columns = super::reading::counted(no_reason, "column");
        out.push(Span::styled("  ·  ", Tone::Faint.style(theme)));
        out.push(Span::styled(
            format!("{columns} with {NO_REASON}"),
            Tone::Needs.style(theme),
        ));
    }
    out
}

/// The Schema box's lines in a chapter, `cols` wide: its tables. The
/// references go under it (`references_rows`), outside the box, since
/// their figure draws boxes of its own.
pub(super) fn schema_rows(
    entities: &[Entity],
    cols: usize,
    theme: &Theme,
) -> Vec<Vec<Span<'static>>> {
    let mut rows: Vec<Vec<Span<'static>>> = Vec::new();
    for e in entities {
        rows.extend(table_rows(e, cols, theme));
        rows.push(Vec::new());
    }
    while rows.last().is_some_and(Vec::is_empty) {
        rows.pop();
    }
    rows
}

/// One entity's table.
fn table_rows(e: &Entity, cols: usize, theme: &Theme) -> Vec<Vec<Span<'static>>> {
    let mut rows: Vec<Vec<Span<'static>>> = Vec::new();
    let faint = Tone::Faint.style(theme);
    let constraints: Vec<Option<String>> = e
        .columns
        .iter()
        .map(|c| schema::constraints_of(e, c))
        .collect();
    let whole = (
        e.columns
            .iter()
            .map(|c| width(&c.name))
            .max()
            .unwrap_or(0)
            .max(6),
        e.columns
            .iter()
            .map(|c| width(c.kind.as_deref().unwrap_or(NOT_SHOWN)))
            .max()
            .unwrap_or(0)
            .max(4),
        constraints
            .iter()
            .map(|c| width(c.as_deref().unwrap_or(NOT_SHOWN)))
            .max()
            .unwrap_or(0)
            .max(11),
    );
    let x_name = 3;
    // Where the why starts with the three that wide.
    let why_at = |(n, t, c): (usize, usize, usize)| x_name + n + 2 + t + 2 + c + 2;
    let capped = (
        whole.0.min(NAME_MOST),
        whole.1.min(TYPE_MOST),
        whole.2.min(CONSTRAINTS_MOST),
    );
    // Each whole, with the why beside them or under them; cut to the caps
    // only where whole they are wider than the column.
    let (name_w, type_w, cons_w) = if why_at(whole) + WHY_BESIDE <= cols
        || why_at(whole) <= cols + 2
        || why_at(capped) == why_at(whole)
    {
        whole
    } else {
        capped
    };
    // Each part's column: the mark, the name, the type, the constraints,
    // the why where it fits beside them.
    let x_type = x_name + name_w + 2;
    let x_cons = x_type + type_w + 2;
    let x_why = x_cons + cons_w + 2;
    let beside = cols >= x_why + WHY_BESIDE;
    let at = |spans: &mut Vec<Span<'static>>, x: usize| {
        let used = kit::spans_width(spans);
        if used < x {
            spans.push(Span::raw(" ".repeat(x - used)));
        }
    };

    let tone = tone_of(e.state);
    let mut head = vec![
        Span::raw(" "),
        Span::styled(e.name.clone(), tone.bold(theme)),
        Span::raw(" "),
    ];
    head.extend(kit::chip(e.state.word(), tone, false, theme));
    if !e.columns.is_empty() {
        // The heads over their columns: beside the name where it ends
        // before them, else on a row of their own under it.
        if kit::spans_width(&head) + 1 > x_type {
            rows.push(kit::fit(head, cols, Style::new()));
            head = Vec::new();
        }
        let mut heads = vec![(x_type, "TYPE"), (x_cons, "CONSTRAINTS")];
        if beside {
            heads.push((x_why, "WHY"));
        }
        for (x, word) in heads {
            at(&mut head, x);
            head.push(Span::styled(word, Tone::Faint.bold(theme)));
        }
    }
    rows.push(kit::fit(head, cols, Style::new()));
    rows.push(vec![
        Span::raw(" "),
        kit::head_rule(cols.saturating_sub(1), theme),
    ]);
    if e.columns.is_empty() && e.indexes.is_empty() {
        let said = if e.state == State::Dropped {
            "dropped whole; its hunks list no columns"
        } else {
            "its hunks show no columns"
        };
        rows.push(vec![
            Span::raw(" ".repeat(x_name)),
            Span::styled(said, Tone::Dim.style(theme)),
        ]);
        return rows;
    }
    let why_spans = |why: &str, beside: bool| -> Vec<Vec<Span<'static>>> {
        let w = if beside {
            cols.saturating_sub(x_why)
        } else {
            cols.saturating_sub(UNDER)
        };
        if why.is_empty() {
            return vec![vec![Span::styled(NO_REASON, Tone::Needs.bold(theme))]];
        }
        wrap(why, w.max(10))
            .into_iter()
            .map(|l| vec![Span::styled(l, Tone::Text.style(theme))])
            .collect()
    };
    let with_why = |rows: &mut Vec<Vec<Span<'static>>>,
                    mut row: Vec<Span<'static>>,
                    why: &str,
                    beside: bool| {
        let lines = why_spans(why, beside);
        if beside {
            for (i, line) in lines.into_iter().enumerate() {
                if i > 0 {
                    row = Vec::new();
                }
                at(&mut row, x_why);
                row.extend(line);
                rows.push(row.clone());
            }
        } else {
            rows.push(row);
            for line in lines {
                let mut under = vec![Span::raw(" ".repeat(UNDER))];
                under.extend(line);
                rows.push(under);
            }
        }
    };
    for (c, cons) in e.columns.iter().zip(&constraints) {
        let tone = tone_of(c.state);
        let mut row = vec![
            Span::raw(" "),
            Span::styled(
                c.state.mark(),
                match c.state {
                    State::Changed => Tone::Dim.bold(theme),
                    s => tone_of(s).bold(theme),
                },
            ),
            Span::raw(" "),
            Span::styled(padded(&c.name, name_w), tone.style(theme)),
        ];
        at(&mut row, x_type);
        match &c.kind {
            Some(k) => row.push(Span::styled(padded(k, type_w), Tone::Text.style(theme))),
            None => row.push(Span::styled(padded(NOT_SHOWN, type_w), faint)),
        }
        at(&mut row, x_cons);
        match cons {
            Some(k) => row.push(Span::styled(padded(k, cons_w), Tone::Dim.style(theme))),
            None => row.push(Span::styled(padded(NOT_SHOWN, cons_w), faint)),
        }
        if !beside {
            row = kit::fit(row, cols, Style::new());
        }
        with_why(&mut rows, row, &c.why, beside);
    }
    // An index's key whole, its why beside it only where the key ends
    // before the why's column, else under it, and the key wrapped where
    // it is wider than the column.
    for i in &e.indexes {
        let word = if i.unique { "UNIQUE " } else { "INDEX  " };
        let key = format!("({})", i.columns.join(", "));
        let lead = x_name + width(word);
        let fits = beside && lead + width(&key) + 2 <= x_why;
        let mut lines = wrap(&key, cols.saturating_sub(lead).max(10)).into_iter();
        let mut row = vec![
            Span::raw(" ".repeat(x_name)),
            Span::styled(word, Tone::Faint.bold(theme)),
            Span::styled(lines.next().unwrap_or_default(), Tone::Text.style(theme)),
        ];
        for more in lines {
            rows.push(row);
            row = vec![
                Span::raw(" ".repeat(lead)),
                Span::styled(more, Tone::Text.style(theme)),
            ];
        }
        with_why(&mut rows, row, &i.why, fits);
    }
    rows
}

/// The references, `cols` wide, none where no entity has any: the figure
/// where they lay out and fit, else a list; a reference to a table no hunk
/// shows listed under the figure. `added` names the tables some chapter's
/// schema adds.
pub(super) fn references_rows(
    entities: &[Entity],
    added: &HashSet<String>,
    cols: usize,
    theme: &Theme,
) -> Vec<Vec<Span<'static>>> {
    if entities.iter().all(|e| e.references.is_empty()) {
        return Vec::new();
    }
    // A reference as a line of the list, wrapped rather than cut.
    let line = |from: &str, r: &schema::Reference| -> Vec<Vec<Span<'static>>> {
        let tone = if r.removed { Tone::Failed } else { Tone::Text };
        wrap(
            &schema::reference_line(from, r, added),
            cols.saturating_sub(3).max(10),
        )
        .into_iter()
        .enumerate()
        .map(|(i, text)| {
            let lead = match (i, r.removed) {
                (0, true) => " − ",
                (0, false) => " → ",
                _ => "   ",
            };
            vec![
                Span::styled(lead, tone.bold(theme)),
                Span::styled(text, tone.style(theme)),
            ]
        })
        .collect()
    };
    let dropped: HashSet<&str> = entities
        .iter()
        .filter(|e| e.state == State::Dropped)
        .map(|e| e.name.as_str())
        .collect();
    // Each group of tables joined by references a figure of its own, or
    // listed where it doesn't lay out or fit; then what points at a table
    // no hunk shows.
    let mut rows: Vec<Vec<Span<'static>>> = Vec::new();
    for (i, group) in schema::groups(entities).iter().enumerate() {
        match figure(group, &dropped, added, cols, theme) {
            Some(drawn) => {
                if i > 0 {
                    rows.push(Vec::new());
                }
                rows.extend(drawn);
            }
            None => {
                for e in group {
                    for r in &e.references {
                        rows.extend(line(&e.name, r));
                    }
                }
            }
        }
    }
    for e in entities {
        for r in e.references.iter().filter(|r| r.table.is_none()) {
            rows.extend(line(&e.name, r));
        }
    }
    rows
}

/// The references as boxes and arrows, `None` where they don't lay out
/// or are wider than `cols`. `dropped` names the tables the change drops.
fn figure(
    entities: &[Entity],
    dropped: &HashSet<&str>,
    added: &HashSet<String>,
    cols: usize,
    theme: &Theme,
) -> Option<Vec<Vec<Span<'static>>>> {
    let layout = schema::layout(entities)?;
    let kind = |table: &str| -> (&'static str, Tone) {
        if dropped.contains(table) {
            ("dropped", Tone::Failed)
        } else if added.contains(table) {
            ("", Tone::Accent)
        } else {
            ("existing", Tone::Faint)
        }
    };
    let box_w = |table: &str| {
        let (tag, _) = kind(table);
        (width(table) + 4).max(if tag.is_empty() { 0 } else { width(tag) + 6 })
    };
    let columns = layout.boxes.iter().map(|b| b.column).max().unwrap_or(0) + 1;
    let mut col_w = vec![0usize; columns];
    for b in &layout.boxes {
        col_w[b.column] = col_w[b.column].max(box_w(&b.table));
    }
    // Each gap as wide as its widest arrow's label and its ends.
    let mut gap_w = vec![0usize; columns.saturating_sub(1)];
    for a in &layout.arrows {
        let c = layout.boxes[a.from].column;
        gap_w[c] = gap_w[c].max(width(&schema::arrow_label(&a.reference)) + 6);
    }
    let mut col_x = vec![1usize; columns];
    for c in 1..columns {
        col_x[c] = col_x[c - 1] + col_w[c - 1] + gap_w[c - 1];
    }
    let total = col_x[columns - 1] + col_w[columns - 1];
    if total > cols {
        return None;
    }
    let mut grid: Vec<Vec<(char, Style)>> = vec![Vec::new(); layout.rows];
    let put = |grid: &mut Vec<Vec<(char, Style)>>, y: usize, x: usize, text: &str, style: Style| {
        let row = &mut grid[y];
        let mut at = x;
        for c in text.chars() {
            while row.len() <= at {
                row.push((' ', Style::new()));
            }
            row[at] = (c, style);
            at += width(c.encode_utf8(&mut [0; 4])).max(1);
        }
    };
    for b in &layout.boxes {
        let (tag, tone) = kind(&b.table);
        let edge = match tone {
            Tone::Faint => Style::new().fg(kit::border(theme)),
            t => t.style(theme),
        };
        let (x, w) = (col_x[b.column], box_w(&b.table));
        put(
            &mut grid,
            b.top,
            x,
            &format!("╭{}╮", "─".repeat(w - 2)),
            edge,
        );
        for y in b.top + 1..b.bottom {
            put(&mut grid, y, x, "│", edge);
            put(&mut grid, y, x + w - 1, "│", edge);
        }
        put(
            &mut grid,
            b.bottom,
            x,
            &format!("╰{}╯", "─".repeat(w - 2)),
            edge,
        );
        let name = match tone {
            Tone::Faint => Tone::Dim.bold(theme),
            t => t.bold(theme),
        };
        put(&mut grid, b.top + 1, x + 2, &b.table, name);
        if !tag.is_empty() {
            put(
                &mut grid,
                b.bottom,
                x + 2,
                &format!(" {tag} "),
                tone.style(theme),
            );
        }
    }
    for a in &layout.arrows {
        let (from, to) = (&layout.boxes[a.from], &layout.boxes[a.to]);
        let start = col_x[from.column] + box_w(&from.table);
        let end = col_x[to.column];
        let tone = if a.reference.removed {
            Tone::Failed
        } else {
            Tone::Accent
        };
        let line = tone.style(theme);
        put(&mut grid, a.row, start, &"─".repeat(end - start - 1), line);
        put(&mut grid, a.row, end - 1, "▶", line);
        let label = format!(" {} ", schema::arrow_label(&a.reference));
        let text = if a.reference.removed {
            Tone::Failed.style(theme)
        } else {
            Tone::Text.style(theme)
        };
        put(&mut grid, a.row, start + 1, &label, text);
        if a.reference.on_delete.is_none() {
            let at = start + 1 + width(&label) - width("on delete not shown ");
            put(
                &mut grid,
                a.row,
                at,
                "on delete not shown",
                Tone::Faint.style(theme),
            );
        }
    }
    Some(
        grid.into_iter()
            .map(|row| {
                let mut spans: Vec<Span<'static>> = Vec::new();
                for (c, style) in row {
                    match spans.last_mut() {
                        Some(last) if last.style == style => last.content.to_mut().push(c),
                        _ => spans.push(Span::styled(c.to_string(), style)),
                    }
                }
                spans
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::{Column, Index, Reference};

    /// The Schema box's lines and the references under it.
    fn both(
        entities: &[Entity],
        added: &HashSet<String>,
        cols: usize,
        theme: &Theme,
    ) -> Vec<Vec<Span<'static>>> {
        let mut rows = schema_rows(entities, cols, theme);
        rows.extend(references_rows(entities, added, cols, theme));
        rows
    }

    fn text(rows: &[Vec<Span<'static>>]) -> Vec<String> {
        rows.iter()
            .map(|r| r.iter().map(|s| s.content.as_ref()).collect::<String>())
            .collect()
    }

    fn check_ins() -> Vec<Entity> {
        let col = |name: &str, kind: Option<&str>, why: &str| Column {
            name: name.into(),
            state: State::Added,
            kind: kind.map(str::to_string),
            constraints: None,
            why: why.into(),
        };
        let reference = |cols: &[&str], table: &str, on: Option<&str>| Reference {
            columns: cols.iter().map(|c| c.to_string()).collect(),
            table: Some(table.into()),
            on_delete: on.map(str::to_string),
            removed: false,
            name: None,
        };
        vec![
            Entity {
                name: "check_ins".into(),
                state: State::Added,
                hunks: vec!["db/m.sql#1".into()],
                columns: vec![
                    col(
                        "event_id",
                        Some("bigint"),
                        "which event the guest arrived at",
                    ),
                    col("person_id", Some("bigint"), "who arrived"),
                    col("checked_in_by", None, ""),
                ],
                indexes: vec![Index {
                    columns: vec!["event_id".into(), "person_id".into()],
                    unique: true,
                    why: "a guest checks in once per event".into(),
                }],
                references: vec![
                    reference(&["event_id"], "events", Some("cascade")),
                    reference(&["person_id"], "people", Some("restrict")),
                    reference(&["checked_in_by"], "people", None),
                ],
            },
            Entity {
                name: "badges".into(),
                state: State::Added,
                hunks: vec!["db/m.sql#1".into()],
                columns: vec![col(
                    "check_in_id",
                    Some("bigint"),
                    "the check-in it was printed for",
                )],
                indexes: Vec::new(),
                references: vec![reference(&["check_in_id"], "check_ins", Some("cascade"))],
            },
        ]
    }

    #[test]
    fn a_long_name_puts_the_heads_on_a_row_of_their_own_over_their_columns() {
        let mut entities = check_ins();
        entities[0].name = "customer_billing_preferences_for_events".into();
        let added = schema::added([entities.as_slice()]);
        let rows = text(&both(&entities, &added, 160, &Theme::DARK));
        let heads = rows.iter().find(|r| r.contains("TYPE")).unwrap();
        let event = rows.iter().find(|r| r.contains("+ event_id")).unwrap();
        assert_eq!(heads.find("TYPE"), event.find("bigint"), "{heads}\n{event}");
    }

    #[test]
    fn the_references_figure_is_left_out_of_the_schema_box() {
        let entities = check_ins();
        let added = schema::added([entities.as_slice()]);
        let tables = text(&schema_rows(&entities, 160, &Theme::DARK)).join("\n");
        assert!(!tables.contains('╭') && !tables.contains("▶"), "{tables}");
        let references = text(&references_rows(&entities, &added, 160, &Theme::DARK)).join("\n");
        assert!(references.contains("▶"), "{references}");
        assert!(references_rows(&[], &added, 160, &Theme::DARK).is_empty());
    }

    #[test]
    fn a_long_type_shows_whole_where_it_fits() {
        let mut entities = check_ins();
        entities[0].columns[0].kind = Some("timestamp with time zone".into());
        let added = schema::added([entities.as_slice()]);
        let all = text(&both(&entities, &added, 160, &Theme::DARK)).join("\n");
        assert!(all.contains("timestamp with time zone"), "{all}");
    }

    #[test]
    fn a_wide_column_draws_four_columns_and_the_figure() {
        let entities = check_ins();
        let added = schema::added([entities.as_slice()]);
        let rows = text(&both(&entities, &added, 160, &Theme::DARK));
        let all = rows.join("\n");
        let count = text(&[schema_count(&entities, &Theme::DARK)]).join("");
        assert_eq!(count, "2 tables changed  ·  1 column with no reason given");
        let row = rows.iter().find(|r| r.contains("checked_in_by")).unwrap();
        assert!(row.contains(NOT_SHOWN) && row.contains(NO_REASON), "{row}");
        let event = rows.iter().find(|r| r.contains("+ event_id")).unwrap();
        assert!(
            event.contains("→ events") && event.contains("which event"),
            "{event}"
        );
        assert!(all.contains("UNIQUE (event_id, person_id)"), "{all}");
        // The figure: existing tables marked, both arrows into people.
        assert!(all.contains(" existing "), "{all}");
        assert!(all.contains("person_id · on delete restrict"), "{all}");
        assert!(all.contains("checked_in_by · on delete not shown"), "{all}");
        assert_eq!(all.matches("▶").count(), 4, "{all}");
    }

    #[test]
    fn a_narrow_column_wraps_each_why_under_its_row_and_lists_the_references() {
        let entities = check_ins();
        let added = schema::added([entities.as_slice()]);
        let rows = text(&both(&entities, &added, 50, &Theme::DARK));
        let all = rows.join("\n");
        let at = rows.iter().position(|r| r.contains("+ event_id")).unwrap();
        assert!(!rows[at].contains("which"), "{}", rows[at]);
        assert!(rows[at + 1].starts_with("     which event"), "{all}");
        assert!(rows.iter().all(|r| width(r) <= 50), "{all}");
        assert!(!all.contains("▶"), "no figure: {all}");
        assert!(
            all.contains("check_ins (person_id) → people (existing), on\n   delete restrict"),
            "{all}"
        );
    }

    #[test]
    fn a_dropped_table_with_no_columns_shows_none() {
        let entities = vec![Entity {
            name: "legacy_rsvps".into(),
            state: State::Dropped,
            hunks: vec!["db/m.sql#1".into()],
            ..Default::default()
        }];
        let rows = text(&both(&entities, &HashSet::new(), 120, &Theme::DARK));
        let all = rows.join("\n");
        assert!(
            all.contains("legacy_rsvps") && all.contains("dropped whole"),
            "{all}"
        );
        assert!(!all.contains("TYPE"), "{all}");
    }
}

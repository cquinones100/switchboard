//! A chapter's schema block: the tables (or an ORM's entities) its hunks
//! add, change or drop, each column with its type, its constraints and the
//! one clause on why the change needs it, each index and unique constraint
//! with why, and each reference to another table with its on-delete rule.
//! The story's model gives it (story.rs's `PROMPT`); this module keeps only
//! what the entity's own hunks hold, since a schema rebuilt from DDL spread
//! over several files is where an AI-written change's unneeded columns
//! hide, and a fact made up there would hide them better.
//!
//! So an entity is kept only when the hunks it cites are its chapter's; a
//! column only when one of those hunks holds its name; an index or a
//! reference only when they hold one of its columns, a removed reference
//! also when they hold the name of the constraint it drops. A type, a
//! constraint (by the code the model quotes for it), a referenced table and
//! an on-delete rule are kept only when the hunks hold their text, and are
//! `None` ("not shown") otherwise. Placed against a diff changed since the
//! story was told (place.rs), an entity stays only while every hunk it
//! cites matches one shown with the same changed lines, so a renamed
//! column or a changed rule never shows under the old facts.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// What the change does to a table, a column or a reference.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum State {
    #[default]
    Added,
    Changed,
    Dropped,
}

impl State {
    pub fn word(self) -> &'static str {
        match self {
            State::Added => "added",
            State::Changed => "changed",
            State::Dropped => "dropped",
        }
    }

    /// The mark before a column: + added, − dropped, ~ changed.
    pub fn mark(self) -> &'static str {
        match self {
            State::Added => "+",
            State::Changed => "~",
            State::Dropped => "−",
        }
    }

    fn read(value: Option<&Value>) -> State {
        match value.and_then(Value::as_str).map(str::to_ascii_lowercase) {
            Some(s) if s.starts_with("drop") || s.starts_with("remov") => State::Dropped,
            Some(s) if s.starts_with("chang") || s.starts_with("alter") => State::Changed,
            _ => State::Added,
        }
    }
}

/// A column or property: its name, what the change does to it, its type
/// and constraints as the hunks state them (`None` where they state none),
/// and why the change needs it ("" where nothing in the change says).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub name: String,
    pub state: State,
    pub kind: Option<String>,
    pub constraints: Option<Vec<String>>,
    pub why: String,
}

/// An index or unique constraint: its columns in order, whether it is
/// unique, and why.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Index {
    pub columns: Vec<String>,
    pub unique: bool,
    pub why: String,
}

/// A reference to another table: its columns in order (none where the
/// hunks show none, for a dropped constraint they name), the table it
/// points at and its on-delete rule (`None` where no hunk states them),
/// and whether the change removes it.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    pub columns: Vec<String>,
    pub table: Option<String>,
    pub on_delete: Option<String>,
    pub removed: bool,
}

/// A table or entity of a chapter's schema block: its name, what the
/// change does to it, the hunks it comes from by their ids, its columns,
/// indexes and references.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entity {
    pub name: String,
    pub state: State,
    pub hunks: Vec<String>,
    pub columns: Vec<Column>,
    pub indexes: Vec<Index>,
    pub references: Vec<Reference>,
}

/// What the story's prompt asks of a chapter that changes a schema.
pub const PROMPT: &str = "When a chapter's hunks add, change or drop a schema, in any language or tool \
(a migration, an ORM's schema file, DDL), give the chapter a schema: one entry per table or entity, \
with its name, change (\"added\", \"changed\" or \"dropped\"), and hunks, the ids of the chapter's hunks it comes from. \
In columns, each column or property the hunks add, change or drop: its name exactly as the hunks write it, its change, \
its type exactly as the hunks write it or \"\" when no hunk states it, \
its constraints (key, unique, nullable, default), each with says, a few words such as \"not null\" or \"default now()\", \
and code, the text of the hunk that states it, copied exactly, \
and why, one clause on why the change needs that column, or \"\" when nothing in the change says why. \
In indexes, each index and unique constraint: its columns, whether it is unique, and why. \
In references, each reference to another table, new or existing: its columns in order, the table it points at, \
its on_delete rule as the hunks write it or \"\" when no hunk states it, its change (\"added\" or \"dropped\"), \
and its name when the hunks name the constraint. \
Give only what the hunks state: a type, constraint, table or rule no hunk shows is \"\", never guessed. \
Give no schema (an empty list) for a chapter whose hunks change none, and leave out files that only repeat what a migration says, \
such as a migration tool's snapshot.";

/// The shape of a chapter's schema in the answer, for the prompt's JSON.
pub const SHAPE: &str = "\"schema\": [{\"name\": \"...\", \"change\": \"added\", \"hunks\": [\"path#1\"], \
\"columns\": [{\"name\": \"...\", \"change\": \"added\", \"type\": \"...\", \"constraints\": [{\"says\": \"...\", \"code\": \"...\"}], \"why\": \"...\"}], \
\"indexes\": [{\"columns\": [\"...\"], \"unique\": true, \"why\": \"...\"}], \
\"references\": [{\"columns\": [\"...\"], \"table\": \"...\", \"on_delete\": \"...\", \"change\": \"added\", \"name\": \"...\"}]}]";

/// Text made comparable: lowercased, each run of whitespace one space.
fn plain(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

fn text(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default()
}

fn list(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(items)) => items
            .iter()
            .map(|v| text(Some(v)))
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) if !s.trim().is_empty() => vec![text(value)],
        _ => Vec::new(),
    }
}

/// Whether `text` holds `name` with no letter, digit or _ on either side.
fn holds_name(text: &str, name: &str) -> bool {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    text.match_indices(name).any(|(at, _)| {
        !part(text[..at].chars().next_back()) && !part(text[at + name.len()..].chars().next())
    })
}

/// A chapter's schema from the answer's `value`, kept to what its hunks
/// hold. `lookup` resolves a hunk id the answer gives to the diff's, and
/// `held` gives a hunk's text when it is this chapter's, else `None`.
pub fn read(
    value: Option<&Value>,
    lookup: &dyn Fn(&str) -> Option<String>,
    held: &dyn Fn(&str) -> Option<String>,
) -> Vec<Entity> {
    let Some(Value::Array(items)) = value else {
        return Vec::new();
    };
    let mut out: Vec<Entity> = Vec::new();
    for item in items {
        let Value::Object(e) = item else {
            continue;
        };
        let name = text(e.get("name"));
        let mut hunks: Vec<String> = Vec::new();
        let mut texts: Vec<String> = Vec::new();
        for id in list(e.get("hunks")) {
            let Some(id) = lookup(&id) else {
                continue;
            };
            if hunks.contains(&id) {
                continue;
            }
            if let Some(t) = held(&id) {
                hunks.push(id);
                texts.push(t);
            }
        }
        if name.is_empty() || hunks.is_empty() {
            continue;
        }
        let whole = plain(&texts.join("\n"));
        let holds = |s: &str| !s.is_empty() && whole.contains(&plain(s));
        // A name held as a name of its own, not inside a longer one
        // (rsvp_id in signups_rsvp_id_fkey).
        let names = |s: &str| !s.is_empty() && holds_name(&whole, &plain(s));
        let shown = |s: String| holds(&s).then_some(s);
        let mut columns: Vec<Column> = Vec::new();
        if let Some(Value::Array(cols)) = e.get("columns") {
            for c in cols {
                let name = text(c.get("name"));
                if !names(&name) || columns.iter().any(|k| k.name == name) {
                    continue;
                }
                let constraints: Vec<String> = match c.get("constraints") {
                    Some(Value::Array(cs)) => cs
                        .iter()
                        .filter_map(|k| match k {
                            Value::Object(_) => {
                                let says = text(k.get("says"));
                                let code = text(k.get("code"));
                                (!says.is_empty() && holds(&code)).then_some(says)
                            }
                            Value::String(s) => holds(s).then(|| text(Some(k))),
                            _ => None,
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                columns.push(Column {
                    name,
                    state: State::read(c.get("change")),
                    kind: shown(text(c.get("type"))),
                    constraints: (!constraints.is_empty()).then_some(constraints),
                    why: text(c.get("why")),
                });
            }
        }
        let held_columns = |v: Option<&Value>| -> Vec<String> {
            list(v).into_iter().filter(|c| names(c)).collect()
        };
        let mut indexes: Vec<Index> = Vec::new();
        if let Some(Value::Array(idx)) = e.get("indexes") {
            for i in idx {
                let columns = held_columns(i.get("columns"));
                if columns.is_empty() {
                    continue;
                }
                indexes.push(Index {
                    columns,
                    unique: i.get("unique") == Some(&Value::Bool(true)),
                    why: text(i.get("why")),
                });
            }
        }
        let mut references: Vec<Reference> = Vec::new();
        if let Some(Value::Array(refs)) = e.get("references") {
            for r in refs {
                let columns = held_columns(r.get("columns"));
                let removed = State::read(r.get("change")) == State::Dropped;
                let named = names(&text(r.get("name")));
                if columns.is_empty() && !(removed && named) {
                    continue;
                }
                references.push(Reference {
                    columns,
                    table: Some(text(r.get("table"))).filter(|t| names(t)),
                    on_delete: shown(text(r.get("on_delete"))),
                    removed,
                });
            }
        }
        out.push(Entity {
            name,
            state: State::read(e.get("change")),
            hunks,
            columns,
            indexes,
            references,
        });
    }
    out
}

/// An entity placed against a diff changed since the story was told:
/// each hunk it cites mapped to the one shown with the same changed lines
/// (`shown`, `None` where none or several match), or `None`, dropping it,
/// when any has no such hunk.
pub fn place(entity: &Entity, shown: &dyn Fn(&str) -> Option<String>) -> Option<Entity> {
    let hunks: Option<Vec<String>> = entity.hunks.iter().map(|id| shown(id)).collect();
    Some(Entity {
        hunks: hunks?,
        ..entity.clone()
    })
}

/// The names of the tables some chapter's schema adds: any other a
/// reference points at already exists.
pub fn added<'a>(blocks: impl IntoIterator<Item = &'a [Entity]>) -> HashSet<String> {
    blocks
        .into_iter()
        .flatten()
        .filter(|e| e.state == State::Added)
        .map(|e| e.name.clone())
        .collect()
}

/// What no hunk states, said where a fact would be.
pub const NOT_SHOWN: &str = "not shown";
/// What a column with no reason says, so review stops on it.
pub const NO_REASON: &str = "no reason given";

/// A column's constraints as one line, with the tables its live references
/// point at: "not null · → events"; `None` with neither.
pub fn constraints_of(entity: &Entity, column: &Column) -> Option<String> {
    let mut parts: Vec<String> = column.constraints.clone().unwrap_or_default();
    for r in &entity.references {
        if let Some(table) = &r.table
            && r.columns.contains(&column.name)
        {
            parts.push(if r.removed {
                format!("→ {table}, removed")
            } else {
                format!("→ {table}")
            });
        }
    }
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// A reference as a line of a list, from `from`: "check_ins (event_id) →
/// events, existing, on delete cascade"; "removed" first when it is.
pub fn reference_line(from: &str, r: &Reference, added: &HashSet<String>) -> String {
    let cols = if r.columns.is_empty() {
        NOT_SHOWN.to_string()
    } else {
        r.columns.join(", ")
    };
    let to = match &r.table {
        Some(t) if !added.contains(t) && !r.removed => format!("{t} (existing)"),
        Some(t) => t.clone(),
        None => NOT_SHOWN.to_string(),
    };
    let on = r
        .on_delete
        .as_ref()
        .map_or("on delete not shown".to_string(), |o| {
            format!("on delete {o}")
        });
    let removed = if r.removed { "removed: " } else { "" };
    format!("{removed}{from} ({cols}) → {to}, {on}")
}

/// A Markdown table cell: its pipes and line breaks made safe.
fn cell(text: &str) -> String {
    text.replace('|', "\\|").replace('\n', " ")
}

/// A chapter's schema block as Markdown: each entity a line naming it and
/// what the change does to it, a table of its columns, its indexes under
/// it, then the references as a list.
pub fn markdown(entities: &[Entity], added: &HashSet<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    if entities.is_empty() {
        return out;
    }
    out.push("**Schema**".into());
    out.push(String::new());
    for e in entities {
        out.push(format!("`{}` {}", e.name, e.state.word()));
        out.push(String::new());
        if !e.columns.is_empty() {
            out.push("| Column | Type | Constraints | Why |".into());
            out.push("| --- | --- | --- | --- |".into());
            for c in &e.columns {
                out.push(format!(
                    "| {} `{}` | {} | {} | {} |",
                    c.state.mark(),
                    cell(&c.name),
                    cell(c.kind.as_deref().unwrap_or(NOT_SHOWN)),
                    cell(&constraints_of(e, c).unwrap_or_else(|| NOT_SHOWN.into())),
                    cell(if c.why.is_empty() { NO_REASON } else { &c.why }),
                ));
            }
            out.push(String::new());
        }
        for i in &e.indexes {
            let why = if i.why.is_empty() { NO_REASON } else { &i.why };
            out.push(format!(
                "- {} ({}): {why}",
                if i.unique { "Unique" } else { "Index" },
                i.columns.join(", ")
            ));
        }
        if !e.indexes.is_empty() {
            out.push(String::new());
        }
    }
    let refs: Vec<String> = entities
        .iter()
        .flat_map(|e| {
            e.references
                .iter()
                .map(|r| format!("- {}", reference_line(&e.name, r, added)))
        })
        .collect();
    if !refs.is_empty() {
        out.push("References:".into());
        out.push(String::new());
        out.extend(refs);
        out.push(String::new());
    }
    out
}

/// A box of the references' figure: its table, its column (from the left)
/// and the rows its arrows leave or reach it on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Box_ {
    pub table: String,
    pub column: usize,
    pub top: usize,
    pub bottom: usize,
}

/// An arrow of the figure: from the box `from` to the box `to` (by their
/// places in `boxes`), on `row`, its reference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrow {
    pub from: usize,
    pub to: usize,
    pub row: usize,
    pub reference: Reference,
}

/// The references laid out as boxes in columns, each arrow on a row of its
/// own from one column to the next: a table that points at others left of
/// what it points at. `None` where no layout of that kind draws every
/// reference (one pointing at its own table or back across, two boxes of
/// a column whose arrows interleave), which the view lists instead.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layout {
    pub boxes: Vec<Box_>,
    pub arrows: Vec<Arrow>,
    pub rows: usize,
}

/// The figure of `entities`' references whose table is known; `None` when
/// they don't lay out (`Layout`), or there are none.
pub fn layout(entities: &[Entity]) -> Option<Layout> {
    let refs: Vec<(&str, &Reference)> = entities
        .iter()
        .flat_map(|e| e.references.iter().map(move |r| (e.name.as_str(), r)))
        .filter(|(_, r)| r.table.is_some())
        .collect();
    if refs.is_empty() {
        return None;
    }
    // The tables in the order they come, each its arrows out.
    let mut tables: Vec<String> = Vec::new();
    for (from, r) in &refs {
        for t in [from.to_string(), r.table.clone().unwrap_or_default()] {
            if !tables.contains(&t) {
                tables.push(t);
            }
        }
    }
    let at = |t: &str| tables.iter().position(|x| x == t).expect("listed");
    let edges: Vec<(usize, usize)> = refs
        .iter()
        .map(|(f, r)| (at(f), at(r.table.as_deref().unwrap_or_default())))
        .collect();
    // Each table's depth: 0 for one pointing at nothing, else one more than
    // the deepest it points at; a loop has none.
    let mut depth: Vec<Option<usize>> = vec![None; tables.len()];
    fn depth_of(
        t: usize,
        edges: &[(usize, usize)],
        depth: &mut Vec<Option<usize>>,
        seen: &mut Vec<bool>,
    ) -> Option<usize> {
        if let Some(d) = depth[t] {
            return Some(d);
        }
        if seen[t] {
            return None;
        }
        seen[t] = true;
        let mut d = 0;
        for &(f, to) in edges {
            if f == t {
                d = d.max(depth_of(to, edges, depth, seen)? + 1);
            }
        }
        depth[t] = Some(d);
        Some(d)
    }
    for t in 0..tables.len() {
        depth_of(t, &edges, &mut depth, &mut vec![false; tables.len()])?;
    }
    let depth: Vec<usize> = depth.into_iter().map(Option::unwrap_or_default).collect();
    let deepest = *depth.iter().max().unwrap_or(&0);
    // An arrow only between neighboring columns.
    if edges.iter().any(|&(f, t)| depth[f] != depth[t] + 1) {
        return None;
    }
    // The arrows in order: by the source's first place, then the target's.
    let mut order: Vec<usize> = (0..edges.len()).collect();
    order.sort_by_key(|&i| (deepest - depth[edges[i].0], edges[i].0, edges[i].1));
    // Rows: one an arrow, the next right under it when it joins the same
    // two tables, else two rows on, for the borders of a box that ends and
    // one that starts on either side.
    let mut rows = vec![0usize; edges.len()];
    let mut row = 1;
    for (k, &i) in order.iter().enumerate() {
        if k > 0 {
            row += if edges[order[k - 1]] == edges[i] {
                1
            } else {
                3
            };
        }
        rows[i] = row;
    }
    let mut boxes: Vec<Box_> = Vec::new();
    let mut index: HashMap<usize, usize> = HashMap::new();
    for (t, name) in tables.iter().enumerate() {
        let on: Vec<usize> = edges
            .iter()
            .enumerate()
            .filter(|(_, (f, to))| *f == t || *to == t)
            .map(|(i, _)| rows[i])
            .collect();
        let (lo, hi) = (*on.iter().min()?, *on.iter().max()?);
        index.insert(t, boxes.len());
        boxes.push(Box_ {
            table: name.clone(),
            column: deepest - depth[t],
            top: lo - 1,
            bottom: hi + 1,
        });
    }
    // Two boxes of a column may not overlap, nor an arrow pass through a
    // box of its own column's end.
    for (i, a) in boxes.iter().enumerate() {
        for b in boxes.iter().skip(i + 1) {
            if a.column == b.column && a.top <= b.bottom && b.top <= a.bottom {
                return None;
            }
        }
    }
    for (i, &(f, to)) in edges.iter().enumerate() {
        for (t, b) in boxes.iter().enumerate() {
            let ends = [index[&f], index[&to]];
            if !ends.contains(&t)
                && (b.column == boxes[ends[0]].column || b.column == boxes[ends[1]].column)
                && b.top <= rows[i]
                && rows[i] <= b.bottom
            {
                return None;
            }
        }
    }
    let rows_total = boxes.iter().map(|b| b.bottom + 1).max().unwrap_or(0);
    Some(Layout {
        arrows: edges
            .iter()
            .enumerate()
            .map(|(i, &(f, t))| Arrow {
                from: index[&f],
                to: index[&t],
                row: rows[i],
                reference: refs[i].1.clone(),
            })
            .collect(),
        boxes,
        rows: rows_total,
    })
}

/// What an arrow says: its columns, "removed" when it is, and its
/// on-delete rule.
pub fn arrow_label(r: &Reference) -> String {
    let cols = if r.columns.is_empty() {
        NOT_SHOWN.to_string()
    } else {
        r.columns.join(", ")
    };
    let on = r
        .on_delete
        .as_ref()
        .map_or("on delete not shown".to_string(), |o| {
            format!("on delete {o}")
        });
    if r.removed {
        format!("{cols} removed · {on}")
    } else {
        format!("{cols} · {on}")
    }
}

#[cfg(test)]
mod tests;

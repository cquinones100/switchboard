//! A chapter's schema block: the tables (or an ORM's entities) its hunks
//! add, change or drop, each column with its type, its constraints and the
//! one clause on why the change needs it, each index and unique constraint
//! with why, and each reference to another table with its on-delete rule.
//! The story's model gives it (story.rs's `PROMPT`); this module keeps only
//! what the entity's own hunks hold, since a schema rebuilt from DDL spread
//! over several files is where an AI-written change's unneeded columns
//! hide, and a fact made up there would hide them better.
//!
//! So an entity is kept only when every hunk it cites is its chapter's and
//! names it; a column only when they name it; an index or a reference only
//! when they hold the declaration the model quotes for it, with its whole
//! key in order (a dropped reference the hunks name only by its constraint
//! showing none), its table, its constraint's name and its on-delete rule
//! (after its own clause) each kept only when the declaration holds it. A
//! type, or a constraint as the hunk writes it, is kept only in the piece of
//! a line declaring its column, and is `None` ("not shown") otherwise. What a change adds or keeps is checked against what the hunks
//! leave (their context and added lines), what it drops against either side,
//! since a schema file drops with a removed line and a migration with an
//! added one. Placed against a diff changed since the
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
/// whether the change removes it, and its constraint's name where the
/// hunks give one.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reference {
    pub columns: Vec<String>,
    pub table: Option<String>,
    pub on_delete: Option<String>,
    pub removed: bool,
    #[serde(default)]
    pub name: Option<String>,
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
with its name exactly as the hunks write it, change (\"added\", \"changed\" or \"dropped\"), and hunks, the ids of the chapter's hunks it comes from. \
In columns, each column or property the hunks add, change or drop: its name exactly as the hunks write it, its change, \
its type exactly as the hunks write it or \"\" when no hunk states it, \
its constraints (key, unique, nullable, default), each the text of the hunk that states it for that column, copied exactly, such as \"NOT NULL\" or \"DEFAULT now()\", \
and why, one clause on why the change needs that column, or \"\" when nothing in the change says why. \
In indexes, each index and unique constraint: its columns, whether it is unique, code, the text of the hunk that declares it, copied exactly, and why. \
In references, each reference to another table, new or existing: its columns in order, the table it points at, \
its on_delete rule as the hunks write it or \"\" when no hunk states it, its change (\"added\" or \"dropped\"), \
its name when the hunks name the constraint, and code, the text of the hunk that declares or drops it, copied exactly. \
Give only what the hunks state: a type, constraint, table or rule no hunk shows is \"\", never guessed. \
Give no schema (an empty list) for a chapter whose hunks change none, and leave out files that only repeat what a migration says, \
such as a migration tool's snapshot.";

/// The shape of a chapter's schema in the answer, for the prompt's JSON.
pub const SHAPE: &str = "\"schema\": [{\"name\": \"...\", \"change\": \"added\", \"hunks\": [\"path#1\"], \
\"columns\": [{\"name\": \"...\", \"change\": \"added\", \"type\": \"...\", \"constraints\": [\"...\"], \"why\": \"...\"}], \
\"indexes\": [{\"columns\": [\"...\"], \"unique\": true, \"code\": \"...\", \"why\": \"...\"}], \
\"references\": [{\"columns\": [\"...\"], \"table\": \"...\", \"on_delete\": \"...\", \"change\": \"added\", \"name\": \"...\", \"code\": \"...\"}]}]";

/// Text made comparable: lowercased, each run of whitespace one space.
fn plain(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The answer's text, each run of whitespace one space and with no control
/// character, so nothing the model writes reaches a terminal as a command.
fn text(value: Option<&Value>) -> String {
    value
        .and_then(Value::as_str)
        .map(|s| {
            s.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .chars()
                .filter(|c| !c.is_control())
                .collect()
        })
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

/// Where `text` first holds `name` with no letter, digit or _ on either
/// side.
fn name_at(text: &str, name: &str) -> Option<usize> {
    let part = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    if name.is_empty() {
        return None;
    }
    text.match_indices(name)
        .find(|(at, _)| {
            !part(text[..*at].chars().next_back()) && !part(text[at + name.len()..].chars().next())
        })
        .map(|(at, _)| at)
}

/// Whether `text` holds `name` with no letter, digit or _ on either side.
fn holds_name(text: &str, name: &str) -> bool {
    name_at(text, name).is_some()
}

/// Text with each run of whitespace one space, its case kept.
fn spaced(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// One side of an entity's hunks: each line, each run of whitespace one
/// space, and all of them as one text.
struct Side {
    lines: Vec<String>,
    whole: String,
}

impl Side {
    /// The side of `hunks` (lines marked as a diff marks them) that keeps
    /// the lines marked with one of `marks`.
    fn of(hunks: &[String], marks: &[char]) -> Side {
        let lines: Vec<String> = hunks
            .iter()
            .flat_map(|h| h.lines())
            .filter_map(|l| {
                let mut chars = l.chars();
                marks
                    .contains(&chars.next().unwrap_or(' '))
                    .then(|| spaced(chars.as_str()))
            })
            .collect();
        let whole = lines.join(" ");
        Side { lines, whole }
    }

    /// Both sides of `hunks`, each whole: what they removed (context and
    /// removed lines) and what they leave, so a declaration spanning a
    /// changed line and a kept one reads whole on its own side.
    fn either(hunks: &[String]) -> Side {
        let (old, new) = (Side::of(hunks, &[' ', '-']), Side::of(hunks, &[' ', '+']));
        Side {
            lines: old.lines.into_iter().chain(new.lines).collect(),
            whole: format!("{}\n{}", old.whole, new.whole),
        }
    }

    /// Whether it holds `s`, case aside.
    fn holds(&self, s: &str) -> bool {
        !s.trim().is_empty() && plain(&self.whole).contains(&plain(s))
    }

    /// Whether it holds `name` as a name of its own, not inside a longer
    /// one (rsvp_id in signups_rsvp_id_fkey).
    fn names(&self, name: &str) -> bool {
        holds_name(&plain(&self.whole), &plain(name))
    }

    /// Its lines cut into what declares one column each: at each comma
    /// in the fewest brackets of its line (none on a line of its own, the
    /// table's in `CREATE TABLE t (a int, b text)`), a piece naming none of
    /// `columns` going with the one before (Rails' `t.bigint :event_id,
    /// null: false`, `numeric(10, 2)`).
    fn pieces(&self, columns: &[String]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for line in &self.lines {
            let mut depth = 0i32;
            let mut least: Option<i32> = None;
            for c in line.chars() {
                match c {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth -= 1,
                    ',' => least = Some(least.map_or(depth, |l| l.min(depth))),
                    _ => {}
                }
            }
            let least = least.unwrap_or(0);
            depth = 0;
            let mut piece = String::new();
            let mut cut: Vec<String> = Vec::new();
            for c in line.chars() {
                match c {
                    '(' | '[' | '{' => depth += 1,
                    ')' | ']' | '}' => depth -= 1,
                    ',' if depth == least => {
                        cut.push(std::mem::take(&mut piece));
                        continue;
                    }
                    _ => {}
                }
                piece.push(c);
            }
            cut.push(piece);
            let mut joined: Vec<String> = Vec::new();
            for p in cut {
                let lower = plain(&p);
                match joined.last_mut() {
                    Some(last) if !columns.iter().any(|c| holds_name(&lower, &plain(c))) => {
                        last.push(',');
                        last.push_str(&p);
                    }
                    _ => joined.push(p),
                }
            }
            out.extend(joined);
        }
        out
    }
}

/// Whether a piece (`Side::pieces`) gives `column` the type `kind` where a
/// type goes: right after its name (`note text`, Prisma's `note String`,
/// `add_column :t, :note, :text`) or right before it (Rails' `t.text
/// :note`), never in a default or a referenced table.
fn typed(pieces: &[String], column: &str, kind: &str) -> bool {
    let (column, kind) = (plain(column), plain(kind));
    let marks: &[char] = &[' ', ':', ',', '=', '"', '`'];
    !kind.is_empty()
        && pieces.iter().map(|p| plain(p)).any(|p| {
            let Some(at) = name_at(&p, &column) else {
                return false;
            };
            let after = p[at + column.len()..].trim_start_matches(marks);
            // ALTER COLUMN amount TYPE bigint, SET DATA TYPE bigint.
            let after = ["set data type ", "type "]
                .iter()
                .find_map(|w| after.strip_prefix(w))
                .unwrap_or(after);
            let before = p[..at].trim_end_matches(marks);
            let next = after.split_whitespace().next().unwrap_or_default();
            let last = before.split_whitespace().last().unwrap_or_default();
            name_at(after, &kind) == Some(0)
                || holds_name(next, &kind)
                || last.ends_with(&kind) && holds_name(last, &kind)
        })
}

/// Whether `text` says `code` as written, as words of its own, and not
/// as the end of its negation (NULL in NOT NULL).
fn said(text: &str, code: &str) -> bool {
    let edge = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let first = code.chars().next();
    let last = code.chars().last();
    !code.is_empty()
        && text.match_indices(code).any(|(at, _)| {
            let before = &text[..at];
            let after = &text[at + code.len()..];
            !(edge(first) && edge(before.chars().next_back()))
                && !(edge(last) && edge(after.chars().next()))
                && !(before.to_lowercase().ends_with("not ") && !plain(code).starts_with("not "))
        })
}

/// Whether a piece (`Side::pieces`) naming `column` has a fact (`has`).
fn states(pieces: &[String], column: &str, has: &dyn Fn(&str) -> bool) -> bool {
    let column = plain(column);
    pieces
        .iter()
        .any(|p| holds_name(&plain(p), &column) && has(p))
}

/// The key a declaration gives starting at `first`: the innermost brackets
/// holding it, read as names (`(tenant_id, order_id)`, `[:a, :b]`), or
/// `None` where no brackets hold it.
fn key_of(code: &str, first: &str) -> Option<Vec<String>> {
    let mut open: Vec<usize> = Vec::new();
    for (at, c) in code.char_indices() {
        match c {
            '(' | '[' => open.push(at),
            ')' | ']' => {
                let start = open.pop()? + 1;
                let inside = &code[start..at];
                if inside.contains(['(', '[']) || !holds_name(inside, first) {
                    continue;
                }
                return Some(
                    inside
                        .split(',')
                        .filter_map(|t| {
                            t.trim()
                                .trim_start_matches(':')
                                .split_whitespace()
                                .next()
                                .map(|w| w.trim_matches(['"', '\'', '`']).to_string())
                        })
                        .collect(),
                );
            }
            _ => {}
        }
    }
    None
}

/// Whether the declaration `code` (made plain) gives `columns` as its key,
/// whole and in order: as the brackets holding the first, else each named
/// in turn (or, for Rails' `t.references :event` where `stem`, by its
/// name less `_id`).
fn keyed(code: &str, columns: &[String], stem: bool) -> bool {
    let columns: Vec<String> = columns.iter().map(|c| plain(c)).collect();
    let Some(first) = columns.first() else {
        return false;
    };
    if let Some(key) = key_of(code, first) {
        return key == columns;
    }
    let at = |c: &str| {
        name_at(code, c).or_else(|| name_at(code, c.strip_suffix("_id").filter(|_| stem)?))
    };
    let places: Option<Vec<usize>> = columns.iter().map(|c| at(c)).collect();
    places.is_some_and(|p| p.windows(2).all(|w| w[0] < w[1]))
}

/// The on-delete rule `rule` as the declaration `code` (made plain) gives
/// it, the whole action after its own clause (`ON DELETE`, `on_delete:`,
/// `onDelete:`), never an `ON UPDATE`'s.
fn deletes(code: &str, rule: &str) -> bool {
    let rule = plain(rule).trim_start_matches(':').to_string();
    !rule.is_empty()
        && ["on delete", "on_delete", "ondelete"].iter().any(|clause| {
            code.match_indices(clause).any(|(at, _)| {
                // The whole action: its words up to a comma or a bracket
                // closing around it, or the next clause (SET NULL, not
                // NULL), with its own column list (SET NULL (buyer_id)).
                let rest = code[at + clause.len()..].trim_start_matches([' ', ':', '=', '>']);
                let mut depth = 0;
                let end = rest
                    .char_indices()
                    .find(|&(_, c)| match c {
                        '(' => {
                            depth += 1;
                            false
                        }
                        ')' | ']' | '}' if depth > 0 => {
                            depth -= 1;
                            false
                        }
                        ',' | ';' => depth == 0,
                        ')' | ']' | '}' => true,
                        _ => false,
                    })
                    .map_or(rest.len(), |(i, _)| i);
                let action: Vec<&str> = rest[..end]
                    .split_whitespace()
                    .take_while(|w| !["on", "deferrable", "not", "initially", "match"].contains(w))
                    .map(|w| w.trim_matches([':', '"', '\'']))
                    .collect();
                let action = action.join(" ");
                let bare = action.split(" (").next().unwrap_or_default();
                action == rule || bare == rule
            })
        })
}

/// Text one piece of which a declaration of a reference holds.
const REFERENCE_WORDS: [&str; 6] = [
    "referenc",
    "foreign",
    "belongs_to",
    "relation",
    "constraint",
    "fkey",
];

/// A chapter's schema from the answer's `value`, kept to what its hunks
/// hold. `lookup` resolves a hunk id the answer gives to the diff's, and
/// `held` gives a hunk's lines, each with its diff mark (+, - or a space),
/// when it is this chapter's, else `None`.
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
        // Every hunk it cites must be its chapter's and name it.
        let cited = list(e.get("hunks"));
        let all_held = cited.iter().all(|id| {
            let Some(id) = lookup(id) else {
                return false;
            };
            if !hunks.contains(&id) {
                let Some(t) = held(&id) else {
                    return false;
                };
                if !names_entity(&t, &name) {
                    return false;
                }
                hunks.push(id);
                texts.push(t);
            }
            true
        });
        if !all_held || hunks.is_empty() {
            continue;
        }
        // What the change leaves (its context and added lines), and both
        // sides: an added or changed fact is checked against what it
        // leaves, a dropped one against either, since a migration drops
        // with a line it adds.
        let new = Side::of(&texts, &[' ', '+']);
        let both = Side::either(&texts);
        let side = |s: State| if s == State::Dropped { &both } else { &new };
        let state = State::read(e.get("change"));
        let given: Vec<String> = match e.get("columns") {
            Some(Value::Array(cols)) => cols.iter().map(|c| text(c.get("name"))).collect(),
            _ => Vec::new(),
        };
        let pieces = (new.pieces(&given), both.pieces(&given));
        let mut columns: Vec<Column> = Vec::new();
        if let Some(Value::Array(cols)) = e.get("columns") {
            for c in cols {
                let name = text(c.get("name"));
                let cstate = State::read(c.get("change"));
                let (on, pieces) = if cstate == State::Dropped {
                    (&both, &pieces.1)
                } else {
                    (&new, &pieces.0)
                };
                if !on.names(&name) || columns.iter().any(|k| k.name == name) {
                    continue;
                }
                // Each constraint as the hunk writes it, its literals'
                // case kept, on the piece declaring its column.
                let constraints: Vec<String> = match c.get("constraints") {
                    Some(Value::Array(cs)) => cs
                        .iter()
                        .filter_map(|k| {
                            let code = match k {
                                Value::Object(_) => text(k.get("code")),
                                Value::String(_) => text(Some(k)),
                                _ => return None,
                            };
                            let has = |p: &str| said(&spaced(p), &code);
                            states(pieces, &name, &has).then_some(code)
                        })
                        .collect(),
                    _ => Vec::new(),
                };
                let kind = text(c.get("type"));
                columns.push(Column {
                    state: cstate,
                    kind: typed(pieces, &name, &kind).then_some(kind),
                    constraints: (!constraints.is_empty()).then_some(constraints),
                    why: text(c.get("why")),
                    name,
                });
            }
        }
        let mut indexes: Vec<Index> = Vec::new();
        if let Some(Value::Array(idx)) = e.get("indexes") {
            for i in idx {
                let raw = text(i.get("code"));
                let code = plain(&raw);
                let columns = list(i.get("columns"));
                // Its declaration, an index's (add_index, UNIQUE, KEY) with
                // its whole key in order.
                let declared = new.holds(&raw)
                    && (["index", "unique", "key"]
                        .iter()
                        .any(|w| holds_name(&code, w))
                        || code.contains("add_index"))
                    && keyed(&code, &columns, false);
                if !declared {
                    continue;
                }
                let not_unique = ["unique: false", "unique => false", "unique=false"]
                    .iter()
                    .any(|w| code.contains(w));
                indexes.push(Index {
                    columns,
                    unique: holds_name(&code, "unique") && !not_unique,
                    why: text(i.get("why")),
                });
            }
        }
        let mut references: Vec<Reference> = Vec::new();
        if let Some(Value::Array(refs)) = e.get("references") {
            for r in refs {
                let removed = State::read(r.get("change")) == State::Dropped;
                let on = side(if removed {
                    State::Dropped
                } else {
                    State::Added
                });
                let raw = text(r.get("code"));
                let code = plain(&raw);
                if !on.holds(&raw) || !REFERENCE_WORDS.iter().any(|w| code.contains(w)) {
                    continue;
                }
                let in_code = |s: &str| holds_name(&code, &plain(s));
                // The source's clause before REFERENCES, the target's after
                // it (Prisma's @relation names its table before).
                // The keyword, not a name holding it (external_reference_id).
                let keyword = code.match_indices("referenc").find(|(at, _)| {
                    !code[..*at]
                        .chars()
                        .next_back()
                        .is_some_and(|c| c.is_alphanumeric() || c == '_')
                });
                let (source, target) = match keyword {
                    Some((at, _)) => code.split_at(at),
                    None => (code.as_str(), code.as_str()),
                };
                // Prisma's @relation and Django's ForeignKey(User, ...) name
                // their table where no REFERENCES follows.
                let named_before = code.contains("@relation")
                    || ["foreignkey(", "onetoonefield(", "manytomanyfield("]
                        .iter()
                        .any(|w| code.contains(w));
                // Rails' t.references and belongs_to name the column after
                // the word; elsewhere it comes before.
                let rails = code.contains("references :") || code.contains("belongs_to");
                let keyed = |columns: &[String]| {
                    keyed(source, columns, false) || (rails && keyed(&code, columns, true))
                };
                // The target's table outside its brackets, not a column of
                // it (customers, not id, in REFERENCES customers(id)).
                let mut depth = 0;
                let target: String = if named_before { code.as_str() } else { target }
                    .chars()
                    .filter(|c| {
                        match c {
                            '(' | '[' if !named_before => depth += 1,
                            ')' | ']' => {
                                depth -= 1;
                                return false;
                            }
                            _ => {}
                        }
                        depth == 0
                    })
                    .collect();
                let constraint = Some(text(r.get("name"))).filter(|n| in_code(n));
                // Its key whole and in order; a dropped one the hunks name
                // only by its constraint shows none.
                let mut columns = list(r.get("columns"));
                if !keyed(&columns) {
                    if removed && constraint.is_some() {
                        columns = Vec::new();
                    } else {
                        continue;
                    }
                }
                let on_delete = text(r.get("on_delete"));
                references.push(Reference {
                    columns,
                    table: Some(text(r.get("table"))).filter(|t| holds_name(&target, &plain(t))),
                    on_delete: deletes(&code, &on_delete).then_some(on_delete),
                    removed,
                    name: constraint,
                });
            }
        }
        out.push(Entity {
            name,
            state,
            hunks,
            columns,
            indexes,
            references,
        });
    }
    out
}

/// Whether a hunk's lines (with their marks) name the entity `name`.
fn names_entity(hunk: &str, name: &str) -> bool {
    Side::of(&[hunk.to_string()], &[' ', '+', '-']).names(name)
}

/// An entity placed against a diff changed since the story was told:
/// each hunk it cites mapped to the one shown with the same changed lines
/// (`shown`, `None` where none or several match) whose lines (`lines`,
/// with their marks) still name it, or `None`, dropping it, when any has
/// no such hunk: an edit moving a line to another table drops it.
pub fn place(
    entity: &Entity,
    shown: &dyn Fn(&str) -> Option<String>,
    lines: &dyn Fn(&str) -> Option<String>,
) -> Option<Entity> {
    let hunks: Option<Vec<String>> = entity
        .hunks
        .iter()
        .map(|id| shown(id).filter(|s| lines(s).is_some_and(|l| names_entity(&l, &entity.name))))
        .collect();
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
    let named = r
        .name
        .as_ref()
        .map_or(String::new(), |n| format!(", constraint {n}"));
    format!("{removed}{from} ({cols}) → {to}, {on}{named}")
}

/// A type or constraints as a Markdown code span, so their literals stay
/// as written (`DEFAULT '**pending**'`), its pipes escaped for the table.
fn code_span(text: &str) -> String {
    let ticks = if text.contains('`') { "`` " } else { "`" };
    let close: String = ticks.chars().rev().collect();
    format!(
        "{ticks}{}{close}",
        text.replace('|', "\\|").replace('\n', " ")
    )
}

/// Text for Markdown as written: a backslash before what Markdown would
/// read as markup (a pipe ending a cell, the angle brackets of a tag, as
/// in ARRAY<STRING>), its line breaks spaces.
fn literal(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '\\' | '|' | '<' | '>' => {
                out.push('\\');
                out.push(c);
            }
            '\n' => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

/// A chapter's schema block as Markdown: each entity a line naming it and
/// what the change does to it, a table of its columns (its head alone for
/// one whose hunks show none), its indexes under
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
        out.push("| Column | Type | Constraints | Why |".into());
        out.push("| --- | --- | --- | --- |".into());
        for c in &e.columns {
            out.push(format!(
                "| {} `{}` | {} | {} | {} |",
                c.state.mark(),
                c.name.replace('|', "\\|"),
                c.kind.as_deref().map_or(NOT_SHOWN.into(), code_span),
                constraints_of(e, c).map_or(NOT_SHOWN.into(), |k| code_span(&k)),
                literal(if c.why.is_empty() { NO_REASON } else { &c.why }),
            ));
        }
        out.push(String::new());
        for i in &e.indexes {
            let why = if i.why.is_empty() { NO_REASON } else { &i.why };
            out.push(format!(
                "- {} ({}): {}",
                if i.unique { "Unique" } else { "Index" },
                literal(&i.columns.join(", ")),
                literal(why)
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
                .map(|r| format!("- {}", literal(&reference_line(&e.name, r, added))))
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

/// `entities`' references whose table is known, in groups of tables joined
/// by them, each group its entities with only its references, so each is
/// drawn, or listed, on its own.
pub fn groups(entities: &[Entity]) -> Vec<Vec<Entity>> {
    let mut tables: Vec<String> = Vec::new();
    let mut at = |name: &str| match tables.iter().position(|x| x == name) {
        Some(i) => i,
        None => {
            tables.push(name.to_string());
            tables.len() - 1
        }
    };
    let joins: Vec<(usize, usize)> = entities
        .iter()
        .flat_map(|e| e.references.iter().map(move |r| (e, r)))
        .filter_map(|(e, r)| Some((at(&e.name), at(r.table.as_deref()?))))
        .collect();
    let mut group: Vec<usize> = (0..tables.len()).collect();
    fn root(group: &mut [usize], t: usize) -> usize {
        if group[t] != t {
            group[t] = root(group, group[t]);
        }
        group[t]
    }
    for &(f, t) in &joins {
        let (rf, rt) = (root(&mut group, f), root(&mut group, t));
        group[rf.max(rt)] = rf.min(rt);
    }
    let of: Vec<usize> = (0..tables.len()).map(|t| root(&mut group, t)).collect();
    let mut firsts: Vec<usize> = Vec::new();
    for &g in &of {
        if !firsts.contains(&g) {
            firsts.push(g);
        }
    }
    let group_of = |name: &str| tables.iter().position(|x| x == name).map(|i| of[i]);
    firsts
        .iter()
        .map(|&g| {
            entities
                .iter()
                .filter(|e| group_of(&e.name) == Some(g))
                .filter_map(|e| {
                    let references: Vec<Reference> = e
                        .references
                        .iter()
                        .filter(|r| r.table.is_some())
                        .cloned()
                        .collect();
                    (!references.is_empty()).then(|| Entity {
                        references,
                        ..e.clone()
                    })
                })
                .collect()
        })
        .collect()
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
    let mut depth: Vec<usize> = depth.into_iter().map(Option::unwrap_or_default).collect();
    // A table pointing at none sits right beside what points at it, when
    // all of that is one column (warehouses beside customers, both what
    // orders points at, not under regions).
    for t in 0..tables.len() {
        let from: Vec<usize> = edges
            .iter()
            .filter(|e| e.1 == t)
            .map(|e| depth[e.0])
            .collect();
        if !edges.iter().any(|e| e.0 == t)
            && let Some(&d) = from.first()
            && from.iter().all(|&x| x == d)
        {
            depth[t] = d - 1;
        }
    }
    let deepest = *depth.iter().max().unwrap_or(&0);
    // An arrow only between neighboring columns.
    if edges.iter().any(|&(f, t)| depth[f] != depth[t] + 1) {
        return None;
    }
    // Tables joined by references, each group of them laid out under the
    // one before, so two chains side by side don't share rows.
    let mut group: Vec<usize> = (0..tables.len()).collect();
    fn root(group: &mut [usize], t: usize) -> usize {
        if group[t] != t {
            group[t] = root(group, group[t]);
        }
        group[t]
    }
    for &(f, t) in &edges {
        let (rf, rt) = (root(&mut group, f), root(&mut group, t));
        group[rf.max(rt)] = rf.min(rt);
    }
    let groups: Vec<usize> = (0..edges.len())
        .map(|i| root(&mut group, edges[i].0))
        .collect();
    // The arrows in order, group by group and column by column: a walk
    // keeping each table's arrows together on both ends where it can, else
    // each source's together, else each target's, whichever lays out first.
    let gap = |i: usize| deepest - depth[edges[i].0];
    let mut walked: Vec<usize> = Vec::new();
    let mut firsts: Vec<usize> = groups.clone();
    firsts.sort();
    firsts.dedup();
    for &g in &firsts {
        for c in 0..deepest {
            walked.extend(walk(
                &edges,
                (0..edges.len()).filter(|&i| groups[i] == g && gap(i) == c),
            ));
        }
    }
    let mut by_source: Vec<usize> = (0..edges.len()).collect();
    by_source.sort_by_key(|&i| (groups[i], gap(i), edges[i].0, edges[i].1));
    let mut by_target = by_source.clone();
    by_target.sort_by_key(|&i| (groups[i], gap(i), edges[i].1, edges[i].0));
    // Or each path followed to its end before the next, so the two sides
    // of a diamond (A to B and C, both to D) take tracks of their own.
    let mut followed: Vec<usize> = Vec::new();
    fn follow(t: usize, edges: &[(usize, usize)], done: &mut Vec<usize>) {
        for (i, &(f, to)) in edges.iter().enumerate() {
            if f == t && !done.contains(&i) {
                done.push(i);
                follow(to, edges, done);
            }
        }
    }
    // From the tables nothing points at first, then from any left.
    for pass in [true, false] {
        for &(f, _) in &edges {
            if !pass || !edges.iter().any(|e| e.1 == f) {
                follow(f, &edges, &mut followed);
            }
        }
    }
    [walked, by_source, by_target, followed]
        .iter()
        .find_map(|order| lay(&tables, &edges, &depth, deepest, order, &refs))
}

/// The arrows `ids` (all between the same two columns) in an order that
/// keeps each table's together: from a table with the fewest, each of the
/// current table's in turn, the one to the table with the most left last,
/// then on from that table.
fn walk(edges: &[(usize, usize)], ids: impl Iterator<Item = usize>) -> Vec<usize> {
    let ids: Vec<usize> = ids.collect();
    let mut used = vec![false; edges.len()];
    let mut out: Vec<usize> = Vec::new();
    let touches = |i: usize, t: usize| edges[i].0 == t || edges[i].1 == t;
    let other = |i: usize, t: usize| {
        if edges[i].0 == t {
            edges[i].1
        } else {
            edges[i].0
        }
    };
    loop {
        let left =
            |t: usize, used: &[bool]| ids.iter().filter(|&&i| !used[i] && touches(i, t)).count();
        let Some(mut at) = ids
            .iter()
            .filter(|&&i| !used[i])
            .flat_map(|&i| [edges[i].0, edges[i].1])
            .min_by_key(|&t| (left(t, &used), t))
        else {
            return out;
        };
        loop {
            let mut mine: Vec<usize> = ids
                .iter()
                .copied()
                .filter(|&i| !used[i] && touches(i, at))
                .collect();
            let Some(_) = mine.first() else {
                break;
            };
            mine.sort_by_key(|&i| (left(other(i, at), &used), other(i, at)));
            for &i in &mine {
                used[i] = true;
            }
            let last = *mine.last().expect("one at least");
            out.extend(mine);
            at = other(last, at);
        }
    }
}

/// The figure with its arrows in `order`, `None` where two boxes of a
/// column overlap or an arrow passes through a box.
fn lay(
    tables: &[String],
    edges: &[(usize, usize)],
    depth: &[usize],
    deepest: usize,
    order: &[usize],
    refs: &[(&str, &Reference)],
) -> Option<Layout> {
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

/// What an arrow says: its columns (its constraint's name where it shows
/// none), "removed" when it is, and its
/// on-delete rule.
pub fn arrow_label(r: &Reference) -> String {
    let cols = match (&r.columns[..], &r.name) {
        ([], Some(name)) => name.clone(),
        ([], None) => NOT_SHOWN.to_string(),
        (columns, _) => columns.join(", "),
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
